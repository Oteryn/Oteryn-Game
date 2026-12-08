use crate::play::{Outbox, Stepper, mailbox::lock};
use oteryn_client_runtime::depot::{DepotIntent, DepotReply};
use oteryn_client_runtime::raw_feature::FeatureCommand;
use oteryn_session::{
    CAPABILITY_CROSS_TOWN_DEPOT_V1, CAPABILITY_DEPOT_V1, COMMAND_TYPE_DEPOT_INTENT, CommandStatus,
    DepotOutcome, SessionError,
    container_tree::{
        CAPABILITY_INBOX_CONTAINER_V1, COMMAND_TYPE_INBOX_CONTAINER_OPEN, ContainerViewOutcome,
        decode_container_view_result,
    },
    decode_depot_request,
};

pub(in crate::play) fn is_depot_request(command: &FeatureCommand) -> bool {
    command.capability == CAPABILITY_DEPOT_V1 && command.kind == COMMAND_TYPE_DEPOT_INTENT
}
pub(in crate::play) fn is_inbox_request(command: &FeatureCommand) -> bool {
    command.capability == CAPABILITY_INBOX_CONTAINER_V1
        && command.kind == COMMAND_TYPE_INBOX_CONTAINER_OPEN
}

impl Outbox {
    pub(in crate::play) fn depot_initialize(&self, selected: bool) {
        lock(&self.0).depot.selected = selected;
    }
    pub(in crate::play) fn depot_result(&self, reply: Option<DepotReply>) {
        let mut mailbox = lock(&self.0);
        if reply
            .as_ref()
            .is_some_and(|reply| reply.outcome == DepotOutcome::Moved)
        {
            mailbox.market.details.invalidate_depot_count();
        }
        oteryn_client_ui::depot::apply_result(&mut mailbox.depot, reply);
    }
    pub(in crate::play) fn depot_publish(&self, session: &impl Stepper) {
        {
            let mut mailbox = lock(&self.0);
            mailbox.depot.cross_town_selected =
                session.feature_selected(CAPABILITY_CROSS_TOWN_DEPOT_V1);
            mailbox.depot.inbox_selected = session.feature_selected(CAPABILITY_INBOX_CONTAINER_V1);
            mailbox.depot.replace_items(session.depot_items());
        }
        self.imbue_items_changed();
    }
    pub(in crate::play) async fn depot_container_run(
        &self,
        session: &mut impl Stepper,
        handle: oteryn_session::ItemHandle,
    ) -> Result<(), SessionError> {
        let outcome = session.depot_open_container(handle).await?;
        self.depot_publish(session);
        oteryn_client_ui::depot::apply_container(&mut lock(&self.0).depot, outcome);
        self.item_forge_container_ready(handle);
        Ok(())
    }
    pub(in crate::play) async fn depot_inbox_run(
        &self,
        session: &mut impl Stepper,
        command: &FeatureCommand,
    ) -> Result<(), SessionError> {
        let result = session.feature(command).await?;
        let outcome = match result.status {
            CommandStatus::Accepted => Some(
                decode_container_view_result(&result.payload).map_err(SessionError::ItemView)?,
            ),
            CommandStatus::Rejected if result.payload.is_empty() => None,
            status => {
                return Err(SessionError::InconsistentCommandResult {
                    command_id: result.command_id,
                    status,
                });
            }
        };
        let mut mailbox = lock(&self.0);
        oteryn_client_ui::depot::apply_container(&mut mailbox.depot, outcome);
        if outcome == Some(ContainerViewOutcome::Opened) {
            // The existing inventory windows project the server's domain-14 view.
            mailbox.depot.open = false;
        }
        Ok(())
    }

    pub(in crate::play) async fn depot_cross_town_run(
        &self,
        session: &mut impl Stepper,
        command: &FeatureCommand,
    ) -> Result<(), SessionError> {
        let request = decode_depot_request(
            &command.payload,
            &[
                CAPABILITY_CROSS_TOWN_DEPOT_V1,
                oteryn_session::item_view::CAPABILITY_CONTAINER_MANUAL_SORT_V1,
            ],
        )
        .map_err(|_| SessionError::SessionUnusable)?;
        let reply = session.depot_cross_town(request).await?;
        self.depot_publish(session);
        self.depot_result(reply);
        Ok(())
    }
    pub(in crate::play) async fn depot_run(
        &self,
        session: &mut impl Stepper,
        intent: DepotIntent,
        slot: Option<u32>,
    ) -> Result<(), SessionError> {
        let reply = session.depot(intent, slot).await?;
        self.depot_publish(session);
        self.depot_result(reply);
        Ok(())
    }
}

macro_rules! session_trait {
    ($($methods:tt)*) => {
        super::feature_local_account_achievements::protocol::session_trait! {
            $($methods)*
            fn depot_open_container(&mut self, _handle: oteryn_session::ItemHandle) -> impl std::future::Future<Output = Result<Option<oteryn_client_runtime::depot::ContainerViewOutcome>, oteryn_session::SessionError>> + Send {
                async { Ok(None) }
            }
            fn depot_cross_town(&mut self, _request: oteryn_session::DepotRequest) -> impl std::future::Future<Output = Result<Option<oteryn_session::DepotReply>, oteryn_session::SessionError>> + Send {
                async { Err(oteryn_session::SessionError::CapabilityNotSelected {
                    capability: oteryn_session::CAPABILITY_CROSS_TOWN_DEPOT_V1,
                }) }
            }
            fn depot_items(&self) -> oteryn_client_runtime::depot::Items { Default::default() }
            fn depot(&mut self, _intent: oteryn_session::DepotIntent, _slot: Option<u32>) -> impl std::future::Future<Output = Result<Option<oteryn_session::DepotReply>, oteryn_session::SessionError>> + Send {
                async { Ok(None) }
            }
        }
    };
}
pub(in crate::play) use session_trait;
macro_rules! dispatch {
    ($command:expr, $session:ident, $outbox:ident, $held:ident, $publish:ident; $($arms:tt)*) => {
        super::feature_local_account_achievements::protocol::dispatch! {
            $command, $session, $outbox, $held, $publish;
            Ok(crate::combat_input::PlayCommand::DepotContainer(handle)) => {
                match $outbox.depot_container_run(&mut $session, handle).await {
                    Ok(()) => { $publish(&mut $session, &$outbox, &mut $held); continue; }
                    Err(error) => error,
                }
            }
            Ok(crate::combat_input::PlayCommand::Feature(command))
                if crate::play::feature_0037_depot::protocol::is_depot_request(&command) =>
            {
                match $outbox.depot_cross_town_run(&mut $session, &command).await {
                    Ok(()) => { $publish(&mut $session, &$outbox, &mut $held); continue; }
                    Err(error) => error,
                }
            }
            Ok(crate::combat_input::PlayCommand::Feature(command))
                if crate::play::feature_0037_depot::protocol::is_inbox_request(&command) =>
            {
                match $outbox.depot_inbox_run(&mut $session, &command).await {
                    Ok(()) => { $publish(&mut $session, &$outbox, &mut $held); continue; }
                    Err(error) => error,
                }
            }
            Ok(crate::combat_input::PlayCommand::Depot(intent, slot)) => {
                match $outbox.depot_run(&mut $session, intent, slot).await {
                    Ok(()) => { $publish(&mut $session, &$outbox, &mut $held); continue; }
                    Err(error) => error,
                }
            }
            $($arms)*
        }
    };
}
pub(in crate::play) use dispatch;

#[cfg(all(test, bevy_shell))]
impl Outbox {
    pub(crate) fn bevy_depot_initialize(&self, selected: bool) {
        self.depot_initialize(selected);
    }
    pub(crate) fn bevy_depot_cross_town(&self) {
        lock(&self.0).depot.cross_town_selected = true;
    }
    pub(crate) fn bevy_depot_inbox(&self) {
        lock(&self.0).depot.inbox_selected = true;
    }
    pub(crate) fn bevy_depot_result(&self, reply: Option<DepotReply>) {
        self.depot_result(reply);
    }
    pub(crate) fn bevy_depot_items(&self, items: oteryn_client_runtime::depot::Items) {
        lock(&self.0).depot.replace_items(items);
    }
}
