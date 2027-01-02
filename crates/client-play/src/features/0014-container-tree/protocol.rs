//! Carried/ground container adapter. Depot browsing is not covered.
use crate::play::feature_0230_browse_field::protocol as browse_field;
use crate::play::{Outbox, PlayLink, mailbox::lock};
use oteryn_client_runtime::container_tree::{
    ContainerViewIntent, ContainerViewOutcome, ContainerViews,
};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::container_tree::{
    CAPABILITY_CONTAINER_PAGES_V1, COMMAND_TYPE_CONTAINER_VIEW_SEEK, ContainerSeek,
    decode_container_seek_result,
};
use oteryn_session::{SessionError, SessionEvent};

impl Outbox {
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn container_initialize(&self, views: Option<ContainerViews>) {
        self.container_initialize_with_house_capacity(views, false);
    }
    pub(in crate::play) fn container_initialize_with_house_capacity(
        &self,
        views: Option<ContainerViews>,
        selected: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.containers.house_capacity_v2 = selected;
        oteryn_client_ui::house_container_capacity::project(&mut mailbox.containers, views);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn container_events(&self, events: &[SessionEvent]) {
        lock(&self.0).container_events(events);
    }
    pub(in crate::play) fn container_windows_initialize(
        &self,
        corpse: oteryn_session::OpenContainer,
        pages_selected: bool,
    ) {
        let mut mailbox = lock(&self.0);
        mailbox.containers.pages_selected = pages_selected;
        mailbox.containers.apply_corpse(corpse);
    }
    pub(in crate::play) async fn container_seek(
        &self,
        session: &mut impl crate::play::Stepper,
        command: &FeatureCommand,
    ) -> Result<(), SessionError> {
        let Some(seek) = ContainerSeek::decode(&command.payload) else {
            return Err(SessionError::SessionUnusable);
        };
        if !lock(&self.0).containers.page_request_matches(seek) {
            return Ok(());
        }
        let result = session.feature(command).await?;
        let page = decode_container_seek_result(seek, &result)?;
        let mut mailbox = lock(&self.0);
        if let Some(page) = page {
            mailbox
                .containers
                .apply_page_result(seek, Some((result.server_sequence, page)));
        } else {
            mailbox
                .containers
                .apply_page_refusal(seek, tokio::time::Instant::now().into_std());
        }
        Ok(())
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn container_result(&self, outcome: Option<ContainerViewOutcome>) {
        self.container_view_result(None, outcome);
    }
    /// The server's answer to a container open, for window tests outside `play`.
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn container_opened(&self) {
        self.container_result(Some(ContainerViewOutcome::Opened));
    }

    pub(in crate::play) fn container_view_result(
        &self,
        intent: Option<ContainerViewIntent>,
        outcome: Option<ContainerViewOutcome>,
    ) {
        let mut mailbox = lock(&self.0);
        browse_field::container_result(&mut mailbox.browse_field, intent, outcome);
        oteryn_client_ui::container_tree::protocol::apply_result(&mut mailbox.containers, outcome);
        mailbox.containers.reveal |= outcome == Some(ContainerViewOutcome::Opened);
    }
    pub(in crate::play) fn container_end(&self) {
        let mut mailbox = lock(&self.0);
        mailbox.containers.end();
        browse_field::end(&mut mailbox.browse_field);
    }
}
impl PlayLink {
    pub fn container_panel(&self) -> oteryn_client_ui::container_tree::ContainerPanel {
        lock(&self.mailbox).containers.clone()
    }
    #[cfg(bevy_shell)]
    /// The open view ids and the pending reveal, taken together without cloning the panel.
    pub fn take_containers_reveal(&self) -> (Vec<u8>, bool) {
        let mut mailbox = lock(&self.mailbox);
        let views = mailbox.containers.views.iter().flat_map(|views| &views.views);
        let views = views.map(|view| view.view_id).collect();
        (views, std::mem::take(&mut mailbox.containers.reveal))
    }
}

macro_rules! session_trait {
    ($($methods:tt)*) => {
        super::feature_0004_item_view_move::protocol::session_trait! {
            $($methods)*
            fn open_corpse(&self) -> Option<oteryn_session::OpenContainer> { None }
            fn container_views(&self) -> Option<oteryn_client_runtime::container_tree::ContainerViews> { None }
            fn container_view(&mut self, _intent: oteryn_client_runtime::container_tree::ContainerViewIntent) -> impl std::future::Future<Output = Result<Option<oteryn_client_runtime::container_tree::ContainerViewOutcome>, oteryn_session::SessionError>> + Send {
                async { Err(oteryn_session::SessionError::CapabilityNotSelected { capability: 14 }) }
            }
        }
    };
}
pub(in crate::play) use session_trait;

pub(in crate::play) fn is_page_seek(command: &FeatureCommand) -> bool {
    command.capability == CAPABILITY_CONTAINER_PAGES_V1
        && command.kind == COMMAND_TYPE_CONTAINER_VIEW_SEEK
}

/// A page read without an answer counts as refused, so a background read is made again.
pub(in crate::play) fn seek_dropped(
    mailbox: &mut crate::play::mailbox::Mailbox,
    command: &FeatureCommand,
) {
    if let Some(seek) = ContainerSeek::decode(&command.payload)
        && mailbox.containers.page_request_matches(seek)
    {
        let now = tokio::time::Instant::now().into_std();
        mailbox.containers.apply_page_refusal(seek, now);
    }
}

macro_rules! dispatch {
    ($command:expr, $session:ident, $outbox:ident, $held:ident, $publish:ident; $($arms:tt)*) => {
        super::feature_0004_item_view_move::protocol::dispatch! {
            $command, $session, $outbox, $held, $publish;
            Ok(crate::combat_input::PlayCommand::Feature(command))
                if crate::play::feature_0014_container_tree::protocol::is_page_seek(&command) =>
            {
                match $outbox.container_seek(&mut $session, &command).await {
                    Ok(()) => {
                        $publish(&mut $session, &$outbox, &mut $held);
                        continue;
                    }
                    Err(error) => error,
                }
            }
            Ok(crate::combat_input::PlayCommand::ContainerView(intent)) => {
                match $session.container_view(intent).await {
                    Ok(outcome) => {
                        $outbox.container_view_result(Some(intent), outcome);
                        $publish(&mut $session, &$outbox, &mut $held);
                        continue;
                    }
                    Err(error) => error,
                }
            }
            $($arms)*
        }
    };
}
pub(in crate::play) use dispatch;

impl crate::play::mailbox::Mailbox {
    pub(in crate::play) fn container_events(&mut self, events: &[SessionEvent]) {
        for event in events {
            if let SessionEvent::ContainerViews(delta) = event {
                if oteryn_client_ui::house_container_capacity::project(
                    &mut self.containers,
                    Some(delta.value.clone()),
                ) {
                    self.containers.apply_page_projection(delta.server_sequence);
                }
            } else if let SessionEvent::OpenContainer(delta) = event {
                // A new corpse, a dismissed one, or the same answer again (the same corpse
                // used once more); a change of the shown corpse's content is no open.
                let opened = delta.value.container_handle.is_some()
                    && self.containers.corpse().is_none_or(|shown| {
                        shown.container_handle != delta.value.container_handle
                            || *shown == delta.value
                    });
                self.containers.reveal |= opened;
                self.containers.apply_corpse(delta.value.clone());
            }
        }
    }
}
