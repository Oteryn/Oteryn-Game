use crate::play::{Outbox, mailbox::lock};
use oteryn_client_runtime::server_mechanic::{ServerMechanicCommand, ServerMechanicResponse};
use oteryn_client_ui::browse_field::{BrowseFieldPanel, FeedbackTarget};
use oteryn_session::{
    CommandStatus, ItemHandle, ItemMoveDestination,
    container_tree::{
        CAPABILITY_CONTAINER_TREE_V1, ContainerViewIntent, ContainerViewOutcome, ContainerViews,
        decode_container_view_result,
    },
    item_view::WorldTilePosition,
};
impl Outbox {
    pub(in crate::play) fn browse_field_initialize(&self, selected: bool) {
        lock(&self.0).browse_field.selected = selected;
    }
    pub(in crate::play) fn browse_field_result(
        &self,
        response: &ServerMechanicResponse,
    ) {
        let mut mailbox = lock(&self.0);
        let panel = &mut mailbox.browse_field;
        if !finish_reply(panel) {
            return;
        }
        let waiting = match panel.feedback_target {
            Some(FeedbackTarget::Opening(position)) => Some(FeedbackTarget::AwaitingOpen(position)),
            Some(FeedbackTarget::Up(id)) => Some(FeedbackTarget::AwaitingUp(id)),
            _ => None,
        };
        oteryn_client_ui::browse_field::apply_result(panel, response);
        if waiting.is_some() {
            panel.feedback_target = waiting.filter(|_| {
                matches!(
                    response.status,
                    CommandStatus::Accepted | CommandStatus::DuplicateReplay
                ) && decode_container_view_result(&response.payload)
                    == Ok(ContainerViewOutcome::Opened)
            });
            if panel.feedback_target.is_some() {
                panel.feedback = None;
            }
        }
    }
}

impl Outbox {
    pub(in crate::play) fn browse_field_views(&self, payload: &[u8], appearances: bool) {
        let mut m = lock(&self.0);
        match oteryn_session::container_tree::decode_container_views_with_appearances(
            payload,
            m.browse_field.selected,
            m.containers.house_capacity_v2,
            appearances,
        ) {
            Ok(views) => replace_views(&mut m.browse_field, views),
            Err(_) => {
                invalidate(&mut m.browse_field);
                m.browse_field.feedback = Some(tr!("Invalid container view").into());
            }
        }
    }
    pub(in crate::play) fn browse_field_inventory(
        &self,
        inventory: oteryn_session::CharacterInventory,
    ) {
        lock(&self.0).browse_field.inventory = inventory;
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(in crate::play) fn browse_field_moved(
        &self,
        outcome: Option<oteryn_client_runtime::inventory::MoveResponse>,
    ) {
        if let Some(response) = outcome
            && self.fixture_settle_slot(
                crate::play::mailbox::logout::ExchangeSlot::ItemMove,
                crate::play::mailbox::logout::ExchangeReply::ItemMove { command_id: 1, response },
            )
        {
            return;
        }
        apply_move(&mut lock(&self.0).browse_field, outcome);
    }
}

pub(in crate::play) fn apply_move(
    panel: &mut BrowseFieldPanel,
    outcome: Option<oteryn_client_runtime::inventory::MoveResponse>,
) {
    if finish_reply(panel) {
        panel.feedback = Some(oteryn_client_runtime::inventory::feedback(outcome).into());
    }
}

pub(super) fn request(
    panel: &mut BrowseFieldPanel,
    command: ServerMechanicCommand,
) -> Option<ServerMechanicCommand> {
    let command = oteryn_client_ui::browse_field::request(panel, command)?;
    if let Some(FeedbackTarget::View(id)) = panel.feedback_target
        && position(&panel.views, id).is_none()
    {
        panel.feedback_target =
            (command.capability == CAPABILITY_CONTAINER_TREE_V1).then_some(FeedbackTarget::Up(id));
    }
    Some(command)
}

pub(in crate::play) fn begin_move(
    panel: &mut BrowseFieldPanel,
    source: ItemHandle,
    destination: ItemMoveDestination,
) -> bool {
    if !panel.selected || panel.pending {
        return false;
    }
    let mut targets = panel.views.views.iter().filter(|view| {
        view.browse.is_some_and(|page| {
            view.entries.iter().any(|entry| entry.handle == source)
                || destination == ItemMoveDestination::Ground(page.position)
        })
    });
    panel.pending = true;
    panel.feedback = None;
    panel.feedback_target = targets
        .next()
        .filter(|_| targets.next().is_none())
        .map(|view| FeedbackTarget::View(view.view_id));
    true
}

pub(in crate::play) fn send_failed(panel: &mut BrowseFieldPanel) {
    panel.pending = false;
    panel.feedback_target = None;
    panel.feedback = Some(tr!("The session has ended").into());
}

pub(in crate::play) fn end(panel: &mut BrowseFieldPanel) {
    *panel = BrowseFieldPanel::default();
}

pub(in crate::play) fn cancel_pending(panel: &mut BrowseFieldPanel) {
    if std::mem::take(&mut panel.pending) {
        panel.feedback_target = None;
    }
}

fn finish_reply(panel: &mut BrowseFieldPanel) -> bool {
    if !std::mem::take(&mut panel.pending) {
        return false;
    }
    if panel.feedback_target == Some(FeedbackTarget::Invalidated) {
        panel.feedback_target = None;
        return false;
    }
    true
}

fn invalidate(panel: &mut BrowseFieldPanel) {
    panel.feedback = None;
    panel.feedback_target = panel.pending.then_some(FeedbackTarget::Invalidated);
}

fn position(views: &ContainerViews, id: u8) -> Option<WorldTilePosition> {
    views
        .views
        .iter()
        .find(|view| view.view_id == id)?
        .browse
        .map(|page| page.position)
}

pub(in crate::play) fn container_result(
    panel: &mut BrowseFieldPanel,
    intent: Option<ContainerViewIntent>,
    outcome: Option<ContainerViewOutcome>,
) {
    if let (Some(ContainerViewIntent::Close { view_id }), Some(ContainerViewOutcome::Closed)) =
        (intent, outcome)
        && panel.feedback_target == Some(FeedbackTarget::View(view_id))
        && position(&panel.views, view_id).is_some()
    {
        invalidate(panel);
    }
}

pub(in crate::play) fn replace_views(panel: &mut BrowseFieldPanel, views: ContainerViews) {
    if !views.views.iter().any(|view| view.view_id == panel.view_id) {
        panel.view_id = views.views.first().map_or(0, |view| view.view_id);
    }
    match panel.feedback_target {
        Some(FeedbackTarget::View(id)) => {
            if position(&panel.views, id).is_none_or(|old| position(&views, id) != Some(old)) {
                invalidate(panel);
            }
        }
        Some(target) => {
            let opened = views.views.iter().find(|view| {
                let Some(page) = view.browse else {
                    return false;
                };
                let matches = match target {
                    FeedbackTarget::Opening(tile) | FeedbackTarget::AwaitingOpen(tile) => {
                        page.position == tile
                    }
                    FeedbackTarget::Up(id) | FeedbackTarget::AwaitingUp(id) => id == view.view_id,
                    _ => false,
                };
                matches && position(&panel.views, view.view_id) != Some(page.position)
            });
            if let Some(view) = opened {
                panel.feedback_target = Some(FeedbackTarget::View(view.view_id));
                if matches!(
                    target,
                    FeedbackTarget::AwaitingOpen(_) | FeedbackTarget::AwaitingUp(_)
                ) {
                    panel.feedback = Some(
                        oteryn_client_ui::localization::tr(
                            oteryn_client_runtime::container_tree::feedback(Some(
                                ContainerViewOutcome::Opened,
                            )),
                        )
                        .into(),
                    );
                }
            }
        }
        None => {}
    }
    panel.views = views;
}
