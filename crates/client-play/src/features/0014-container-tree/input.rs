#[path = "input/bulk.rs"]
pub(in crate::play) mod bulk;
use crate::combat_input::PlayCommand;
use crate::play::{GroundItem, PlayLink, PlayView, mailbox::lock};
use oteryn_client_runtime::container_tree::{ContainerViewIntent, ItemHandle};
use oteryn_input_actions::NormalizedInputEvent;

pub(crate) fn ground_handle(item: GroundItem) -> Option<ItemHandle> {
    match item {
        GroundItem::Entity { handle, .. } => handle,
        GroundItem::Map { item, .. } => match item.origin {
            oteryn_session::world_map::MapOrigin::Handle(handle) => Some(handle),
            _ => None,
        },
    }
}
impl PlayView {
    pub(crate) fn selected_ground_container(&self) -> Option<ItemHandle> {
        self.scene()
            .target()
            .and_then(|t| t.item)
            .and_then(ground_handle)
    }
    pub fn container_input(&self, link: &PlayLink, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::container_tree::input::open_key(events) {
            return false;
        }
        if let Some(handle) = self.selected_ground_container() {
            link.container_open(handle);
        }
        true
    }
}
impl PlayLink {
    pub fn inventory_open_container(&self) -> bool {
        let handle = {
            let mailbox = lock(&self.mailbox);
            if mailbox.inventory_shutdown {
                return false;
            }
            mailbox.inventory.selected_item().map(|item| item.handle)
        };
        handle.is_some_and(|handle| self.container_open(handle))
    }
    pub fn container_open(&self, handle: ItemHandle) -> bool {
        self.container_request(|panel| panel.open(handle, None))
    }
    pub fn container_open_nested(
        &self,
        view: u8,
        parent: ItemHandle,
        item: ItemHandle,
        separate: bool,
    ) -> bool {
        self.container_request(|panel| {
            let source = panel
                .views
                .as_ref()?
                .views
                .iter()
                .find(|entry| entry.view_id == view && entry.container_handle == parent)?;
            source.entries.iter().find(|entry| entry.handle == item)?;
            panel.open(item, (!separate).then_some(view))
        })
    }
    pub fn container_move_to_parent(
        &self,
        view: u8,
        container: ItemHandle,
        item: ItemHandle,
        parent: ItemHandle,
    ) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.inventory_shutdown || mailbox.world_input_blocked() {
            return;
        }
        let entry = mailbox
            .containers
            .views
            .as_ref()
            .and_then(|views| {
                views.views.iter().find(|v| {
                    v.view_id == view
                        && v.container_handle == container
                        && v.parent_handle == Some(parent)
                })
            })
            .and_then(|v| v.entries.iter().find(|entry| entry.handle == item))
            .copied();
        if let Some(entry) = entry {
            let drag = oteryn_client_ui::inventory::movement::DragItem {
                handle: item,
                count: entry.count.get(),
                equipped: false,
            };
            // A bag opened from a browsed tile moves up onto that tile.
            let field = mailbox.containers.views.as_ref().and_then(|views| {
                views
                    .views
                    .iter()
                    .find(|view| view.container_handle == parent)?
                    .browse
            });
            let destination = match field {
                Some(field) => oteryn_session::ItemMoveDestination::Ground(field.position),
                None => oteryn_session::ItemMoveDestination::Container(parent, None),
            };
            if mailbox.item_movement.begin(drag) {
                let request = mailbox.item_movement.drop_on(Some(destination), false);
                crate::play::feature_0004_item_view_move::input::send_move(
                    &mut mailbox,
                    &self.commands,
                    request,
                );
            }
        }
    }
    #[cfg(bevy_shell)]
    pub fn container_page_seek(
        &self,
        view_id: u8,
        handle: ItemHandle,
        current: oteryn_session::container_tree::ContainerPage,
        action: oteryn_client_ui::container_tree::pages::PageAction,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked() || mailbox.inventory_shutdown {
            return false;
        }
        let Some(seek) = mailbox
            .containers
            .request_page(view_id, handle, current, action)
        else {
            return false;
        };
        self.enqueue_page_seek(&mut mailbox, seek)
    }
    #[cfg(bevy_shell)]
    pub fn container_load_contents_page(
        &self,
        source: &oteryn_session::container_tree::ContainerView,
        offset: u16,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.world_input_blocked()
            || mailbox.inventory_shutdown
            || mailbox.item_movement.pending
            || mailbox.item_movement.dragged.is_some()
            || mailbox.item_movement.prompt.is_some()
        {
            return false;
        }
        let width = source
            .capacity
            .min(oteryn_session::container_tree::MAX_CONTAINER_VIEW_ENTRIES as u8);
        let Some(seek) = mailbox
            .containers
            .request_contents_page(source, offset, width)
        else {
            return false;
        };
        self.enqueue_page_seek(&mut mailbox, seek)
    }
    #[cfg(bevy_shell)]
    pub fn container_contents_refused(&self) {
        lock(&self.mailbox).containers.feedback = Some(tr!("Item move refused"));
    }
    #[cfg(bevy_shell)]
    pub fn container_refresh_pages(&self) {
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.world_input_blocked()
            && !mailbox.inventory_shutdown
            && !mailbox.item_movement.pending
            && mailbox.item_movement.dragged.is_none()
            && mailbox.item_movement.prompt.is_none()
            && let Some(seek) = mailbox
                .containers
                .request_page_refresh_at(tokio::time::Instant::now().into_std())
        {
            self.enqueue_page_seek(&mut mailbox, seek);
        }
    }
    #[cfg(bevy_shell)]
    fn enqueue_page_seek(
        &self,
        mailbox: &mut crate::play::mailbox::Mailbox,
        seek: oteryn_session::container_tree::ContainerSeek,
    ) -> bool {
        if let Some(command) = oteryn_client_ui::container_tree::pages::seek_command(seek)
            && self.commands.send(PlayCommand::Feature(command)).is_ok()
        {
            return true;
        }
        mailbox.containers.apply_page_result(seek, None);
        false
    }
    #[cfg(bevy_shell)]
    pub fn corpse_dismiss(&self, handle: ItemHandle) {
        lock(&self.mailbox).containers.dismiss_corpse(handle);
    }
    pub fn container_open_selected(&self) -> bool {
        self.container_request(|panel| panel.open_selected())
    }
    pub fn container_up(&self) -> bool {
        self.container_request(|panel| panel.up())
    }
    pub fn container_close(&self) -> bool {
        self.container_request(|panel| panel.close())
    }
    /// Keep the clicked container identity and the emitted intent under one mailbox lock.
    pub fn container_up_bound(&self, view: u8, handle: ItemHandle) -> bool {
        self.container_request(|panel| {
            panel
                .views
                .as_ref()?
                .views
                .iter()
                .find(|entry| entry.view_id == view && entry.container_handle == handle)?
                .parent_handle?;
            if !panel.activate(view) {
                return None;
            }
            panel.up()
        })
    }
    pub fn container_close_bound(&self, view: u8, handle: ItemHandle) -> bool {
        self.container_request(|panel| {
            panel
                .views
                .as_ref()?
                .views
                .iter()
                .find(|entry| entry.view_id == view && entry.container_handle == handle)?;
            if !panel.activate(view) {
                return None;
            }
            panel.close()
        })
    }
    #[cfg(all(any(test, feature = "test-support"), bevy_shell))]
    pub fn bevy_items_fixture(
        outbox: &crate::play::Outbox,
        inventory: Option<oteryn_session::CharacterInventory>,
        views: Option<oteryn_client_runtime::container_tree::ContainerViews>,
        counted: bool,
        equipment: bool,
    ) {
        if views
            .as_ref()
            .is_some_and(|views| views.views.iter().any(|view| view.browse.is_some()))
        {
            outbox.browse_field_initialize(true);
        }
        outbox.inventory_initialize(inventory, counted);
        outbox.equipment_initialize(equipment);
        outbox.container_initialize(views);
        outbox.world_context_initialize(true, false);
        outbox.targeting_initialize(true);
    }
    pub fn container_select(&self, view: u8, handle: ItemHandle) -> bool {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.containers.active != Some(view) && !mailbox.containers.activate(view) {
            return false;
        }
        mailbox.containers.select(handle)
    }
    /// Whether the view is about to show another container.
    pub fn container_view_changes(&self, view: u8) -> bool {
        lock(&self.mailbox).containers.view_changes(view)
    }
    pub fn container_activate(&self, view: u8) -> bool {
        lock(&self.mailbox).containers.activate(view)
    }
    fn container_request(
        &self,
        request: impl FnOnce(
            &mut oteryn_client_ui::container_tree::ContainerPanel,
        ) -> Option<ContainerViewIntent>,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        let Some(intent) = request(&mut mailbox.containers) else {
            return false;
        };
        let sent = mailbox.send_container_view(&self.commands, intent);
        mailbox.containers.open |= sent;
        sent
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(in crate::play) fn inventory_native_open(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<PlayCommand>,
    handle: ItemHandle,
) -> bool {
    let Some(intent) = mailbox.containers.open(handle, None) else {
        return false;
    };
    if commands.send(PlayCommand::ContainerView(intent)).is_err() {
        mailbox.containers.end();
        return false;
    }
    true
}
