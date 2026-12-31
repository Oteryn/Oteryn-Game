use crate::{
    combat_input::PlayCommand,
    play::{
        PlayLink,
        mailbox::{Mailbox, lock},
    },
};
#[cfg(bevy_shell)]
use oteryn_client_runtime::container_tree::{ContainerPage, ContainerView};
use oteryn_client_runtime::inventory::MoveRequest;
use oteryn_session::ItemMoveDestination;
use tokio::sync::mpsc::UnboundedSender;

#[path = "bulk_exchange.rs"]
pub(in crate::play) mod exchange;

impl PlayLink {
    /// Move the displayed source contents, in order, stopping at the first refusal.
    pub fn container_move_all_to(&self, destination_view: u8) -> bool {
        begin(&mut lock(&self.mailbox), &self.commands, destination_view)
    }
    /// Bind both displayed containers and the command to one current session mailbox snapshot.
    #[cfg(bevy_shell)]
    pub fn container_move_all_bound(
        &self,
        source: &ContainerView,
        destination: &ContainerView,
    ) -> bool {
        self.container_move_filtered_bound(source, destination, |_| true)
    }

    #[cfg(bevy_shell)]
    pub fn container_move_filtered_bound(
        &self,
        source: &ContainerView,
        destination: &ContainerView,
        include: impl Fn(&oteryn_session::ItemEntry) -> bool,
    ) -> bool {
        self.container_move_bound(source, destination, None, include)
    }

    #[cfg(bevy_shell)]
    pub fn container_move_loaded_bound(
        &self,
        source: &ContainerView,
        destination: &ContainerView,
        page: ContainerPage,
        entries: &[oteryn_session::ItemEntry],
        include: impl Fn(&oteryn_session::ItemEntry) -> bool,
    ) -> bool {
        self.container_move_bound(source, destination, Some((page, entries)), include)
    }

    #[cfg(bevy_shell)]
    fn container_move_bound(
        &self,
        source: &ContainerView,
        destination: &ContainerView,
        loaded: Option<(ContainerPage, &[oteryn_session::ItemEntry])>,
        include: impl Fn(&oteryn_session::ItemEntry) -> bool,
    ) -> bool {
        let included: std::collections::BTreeSet<_> = loaded
            .map_or(source.entries.as_slice(), |(_, entries)| entries)
            .iter()
            .filter(|entry| include(entry))
            .map(|entry| entry.handle)
            .collect();
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() || mailbox.server_modal.is_active() {
            return false;
        }
        let Some(views) = &mailbox.containers.views else {
            return false;
        };
        if !views.views.iter().any(|view| view == source)
            || !views.views.iter().any(|view| view == destination)
        {
            return false;
        }
        if loaded.is_some_and(|(page, entries)| {
            mailbox.containers.contents_page(source) != Some(page)
                || entries.len() != usize::from(page.total)
                || entries.get(usize::from(page.offset)..) != Some(source.entries.as_slice())
        }) {
            return false;
        }
        begin_for(
            &mut mailbox,
            &self.commands,
            source.view_id,
            destination.view_id,
            loaded.map(|(_, entries)| entries),
            |entry| included.contains(&entry.handle),
        )
    }
}

pub(in crate::play) fn begin(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    destination_view: u8,
) -> bool {
    let Some(source) = mailbox.containers.active else {
        return false;
    };
    begin_for(mailbox, commands, source, destination_view, None, |_| true)
}
fn begin_for(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    source_view: u8,
    destination_view: u8,
    loaded: Option<&[oteryn_session::ItemEntry]>,
    include: impl Fn(&oteryn_session::ItemEntry) -> bool,
) -> bool {
    let movement = &mailbox.item_movement;
    if mailbox.inventory_shutdown
        || mailbox.containers.bulk.pending
        || mailbox.containers.pending
        || movement.pending
        || movement.dragged.is_some()
        || movement.prompt.is_some()
    {
        return false;
    }
    let Some(source) = mailbox
        .containers
        .views
        .as_ref()
        .and_then(|views| views.views.iter().find(|view| view.view_id == source_view))
    else {
        return false;
    };
    let Some(destination) = mailbox.containers.views.as_ref().and_then(|views| {
        views
            .views
            .iter()
            .find(|view| view.view_id == destination_view)
    }) else {
        return false;
    };
    let entries = loaded.unwrap_or(&source.entries);
    if source.browse.is_some()
        || destination.browse.is_some()
        || source.container_handle == destination.container_handle
        || entries.is_empty()
        || entries.len() > 255
    {
        return false;
    }
    if loaded.is_none() && !mailbox.containers.has_all_contents(source) {
        mailbox.containers.feedback = Some(tr!("Item move refused"));
        return false;
    }
    let requests: Vec<_> = entries
        .iter()
        .filter(|entry| include(entry))
        .map(|entry| MoveRequest {
            source: entry.handle,
            destination: ItemMoveDestination::Container(destination.container_handle, None),
            count: None,
        })
        .collect();
    if requests.is_empty()
        || requests
            .iter()
            .any(|request| request.source == destination.container_handle)
    {
        return false;
    }
    mailbox.send_bulk_in_order(commands, requests)
}

pub(in crate::play) fn register(
    mailbox: &mut Mailbox,
    commands: &UnboundedSender<PlayCommand>,
    requests: Vec<MoveRequest>,
) -> bool {
    let sent = exchange::BulkAttempt::first(requests, exchange::Feedback::Item)
        .and_then(|request| mailbox.register_ordered_exchange(commands, request))
        .is_some();
    if !sent && !commands.is_closed() {
        mailbox.item_movement.feedback = Some(tr!("Not sent. Try again."));
    }
    sent
}
