use crate::play::{PlayLink, mailbox::lock};
use oteryn_input_actions::NormalizedInputEvent;

impl PlayLink {
    pub fn inventory_select(&self, handle: oteryn_session::ItemHandle) -> bool {
        let mut mailbox = lock(&self.mailbox);
        !mailbox.inventory_shutdown && mailbox.inventory.select(handle)
    }

    pub fn inventory_input(&self, events: &[NormalizedInputEvent]) -> bool {
        if !oteryn_client_ui::inventory::open_key(events) {
            return false;
        }
        let mut mailbox = lock(&self.mailbox);
        if !mailbox.inventory_shutdown {
            mailbox.inventory.open = true;
        }
        true
    }
}

impl PlayLink {
    pub fn item_drag_begin(&self, item: oteryn_client_ui::inventory::movement::DragItem) -> bool {
        let mut mailbox = lock(&self.mailbox);
        !mailbox.inventory_shutdown
            && !mailbox.logout_pending()
            && mailbox.item_movement.begin(item)
    }
    #[cfg(bevy_shell)]
    pub(crate) fn item_drag_refresh(
        &self,
        item: oteryn_client_ui::inventory::movement::DragItem,
    ) -> bool {
        let mut mailbox = lock(&self.mailbox);
        !mailbox.inventory_shutdown
            && !mailbox.logout_pending()
            && mailbox.item_movement.dragged.is_some_and(|old| old.handle == item.handle)
            && mailbox.item_movement.begin(item)
    }
    pub fn item_drag_abort(&self) {
        lock(&self.mailbox).item_movement.abort();
    }
    pub fn item_drag_drop(&self, destination: Option<oteryn_session::ItemMoveDestination>) {
        self.drop_stack(destination, false, false);
    }

    pub(crate) fn drop_stack(
        &self,
        destination: Option<oteryn_session::ItemMoveDestination>,
        whole: bool,
        single: bool,
    ) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.inventory_shutdown || mailbox.logout_pending() {
            return;
        }
        // The server takes a stack out of an open corpse only whole.
        let looted = mailbox.item_movement.dragged.is_some_and(|item| {
            mailbox.containers.corpse().is_some_and(|corpse| {
                corpse
                    .entries
                    .iter()
                    .any(|entry| entry.handle == item.handle)
            })
        });
        let counted = mailbox.item_count_selected && !looted;
        let destination = destination.map(|destination| {
            oteryn_client_ui::container_manual_sort::drop_destination(
                mailbox.container_manual_sort,
                destination,
            )
        });
        if single
            && mailbox.item_movement.dragged.is_some_and(|item| {
                item.count > 1
                    && (!counted
                        || item.equipped
                        || matches!(
                            destination,
                            Some(oteryn_session::ItemMoveDestination::Equipment(_))
                        ))
            })
        {
            mailbox.item_movement.cancel();
            return;
        }
        let mut request = mailbox
            .item_movement
            .drop_on(destination, counted && (!whole || single));
        if single && mailbox.item_movement.prompt.is_some() {
            request = mailbox.item_movement.confirm(1);
        }
        send_move(&mut mailbox, &self.commands, request);
    }
    pub fn item_move_confirm(&self, count: Option<u32>) {
        let mut mailbox = lock(&self.mailbox);
        if mailbox.inventory_shutdown || mailbox.logout_pending() {
            return;
        }
        let request = if let Some(count) = count {
            mailbox.item_movement.confirm(count)
        } else {
            mailbox.item_movement.cancel();
            None
        };
        send_move(&mut mailbox, &self.commands, request);
    }
    #[cfg(all(test, bevy_shell))]
    pub(crate) fn bevy_manual_sort_fixture(outbox: &crate::play::Outbox, selected: bool) {
        outbox.container_manual_sort_initialize(selected);
    }
    /// Tibia Global's `ToggleManualSortMode`; `false` when the session lacks capability 510.
    pub fn toggle_container_manual_sort(&self) -> bool {
        toggle_manual_sort(&mut lock(&self.mailbox))
    }
    #[must_use]
    pub fn container_manual_sort_active(&self) -> bool {
        lock(&self.mailbox).container_manual_sort.active()
    }
    /// Whether the session negotiated the mode (510) and whether it is on, for the sort menu.
    #[must_use]
    pub fn container_manual_sort_mode(
        &self,
    ) -> oteryn_client_ui::container_manual_sort::ManualSort {
        lock(&self.mailbox).container_manual_sort
    }
    pub fn item_movement(&self) -> oteryn_client_ui::inventory::movement::Movement {
        lock(&self.mailbox).item_movement.clone()
    }
}
/// The session's Manual Sort Mode, shared by the hotkey, the sort menu and the native sort
/// window. Turning the mode off drops a depot deposit held for its slot.
pub(in crate::play) fn toggle_manual_sort(mailbox: &mut crate::play::mailbox::Mailbox) -> bool {
    if mailbox.inventory_shutdown || !mailbox.container_manual_sort.toggle() {
        return false;
    }
    if mailbox.container_manual_sort.active() {
        mailbox.properties.container_sort.fields[3] = "0".into();
    } else if mailbox.depot.held.take().is_some() {
        mailbox.depot.feedback = "";
    }
    true
}
pub(in crate::play) fn send_move(
    mailbox: &mut crate::play::mailbox::Mailbox,
    commands: &tokio::sync::mpsc::UnboundedSender<crate::combat_input::PlayCommand>,
    request: Option<oteryn_client_runtime::inventory::MoveRequest>,
) {
    if let Some(request) = request {
        mailbox.send_move_in_order(commands, request);
    }
}

impl crate::play::PlayView {
    /// Match the existing world gesture priority: targeting and cursor spells own the click.
    pub fn item_world_gesture_eligible(&self, link: &PlayLink) -> bool {
        if self.gameplay_input_blocked(link) || self.cursor_spell.is_some() {
            return false;
        }
        let mailbox = lock(&link.mailbox);
        !mailbox.world_context.armed()
    }
    /// The picture of a shown ground item: its appearance, count and sub-type.
    #[cfg(bevy_shell)]
    pub(crate) fn ground_item_artwork(
        &self,
        item: crate::play::GroundItem,
    ) -> Option<(u16, u32, u32)> {
        use crate::play::GroundItem;
        match item {
            GroundItem::Map { item, .. } => (item.appearance_id != 0)
                .then_some((item.appearance_id, item.count, item.sub_type)),
            GroundItem::Entity { reference, quantity, .. } => self
                .entities
                .iter()
                .find(|entity| entity.entity == reference)
                .and_then(|entity| match entity.detail {
                    oteryn_session::EntityDetail::ObjectWithAppearance { appearance_id, .. } => {
                        Some((appearance_id.get(), quantity, 0))
                    }
                    _ => None,
                }),
        }
    }
    /// The items on the ground in view that the session can name, with their distance from the
    /// character; the nearest first.
    #[cfg(bevy_shell)]
    pub(crate) fn objects_around(&self) -> Vec<(oteryn_session::ItemEntry, u32)> {
        use super::super::feature_0014_container_tree::input::ground_handle;
        let on_ground = self
            .ground_items
            .iter()
            .filter_map(|target| Some((target.tile, target.item?)));
        let dropped = self.entities.iter().filter_map(|entity| {
            let tile = oteryn_renderer::TileCoord::new(entity.position.x, entity.position.y);
            Some((tile, super::state::entity_item(entity)?))
        });
        let mut found: Vec<_> = on_ground
            .chain(dropped)
            .filter(|(_, item)| item.floor() == self.floor)
            .filter_map(|(tile, item)| {
                let (appearance_id, count, sub_type) =
                    self.ground_item_artwork(item).unwrap_or((0, 1, 0));
                let entry = oteryn_session::ItemEntry {
                    appearance_id,
                    handle: ground_handle(item)?,
                    item_definition_ref: item.definition().try_into().ok()?,
                    count: count.try_into().ok()?,
                    sub_type,
                };
                let distance = tile
                    .x
                    .abs_diff(self.own.x)
                    .max(tile.y.abs_diff(self.own.y));
                Some((entry, distance))
            })
            .collect();
        found.sort_by_key(|(_, distance)| *distance);
        found
    }
    pub fn item_floor(&self) -> i16 {
        self.floor
    }
    pub fn item_drag_source(
        &self,
        tile: oteryn_renderer::TileCoord,
    ) -> Option<oteryn_client_ui::inventory::movement::DragItem> {
        let item = self.item_drag_binding(tile)?;
        super::super::feature_0014_container_tree::input::ground_handle(item).map(|handle| {
            oteryn_client_ui::inventory::movement::DragItem {
                equipped: false,
                handle,
                count: item.quantity(),
            }
        })
    }
    #[cfg(bevy_shell)]
    pub(crate) fn shortcut_object_at(
        &self,
        tile: oteryn_renderer::TileCoord,
    ) -> Option<(u32, u32)> {
        use crate::play::GroundItem;
        self.ground_items
            .iter()
            .rev()
            .filter(|target| target.tile == tile)
            .filter_map(|target| target.item)
            .find_map(|ground| match ground {
                GroundItem::Map { item, position, .. }
                    if position.floor == self.floor
                        && matches!(
                            item.definition,
                            oteryn_session::world_map::MapDefinition::Item(_)
                        ) =>
                {
                    Some((ground.definition(), item.sub_type))
                }
                _ => None,
            })
            .or_else(|| {
                self.entities
                    .iter()
                    .rev()
                    .filter(|entity| {
                        entity.position.floor == self.floor
                            && entity.position.x == tile.x
                            && entity.position.y == tile.y
                    })
                    .find_map(super::state::entity_item)
                    .map(|item| (item.definition(), 0))
            })
    }
    /// How the object that `shortcut_object_at` found looks, 0 when the server did not say.
    #[cfg(bevy_shell)]
    pub(crate) fn shortcut_appearance_at(
        &self,
        tile: oteryn_renderer::TileCoord,
        definition: u32,
    ) -> u16 {
        use crate::play::GroundItem;
        self.ground_items
            .iter()
            .rev()
            .filter(|target| target.tile == tile)
            .find_map(|target| match target.item {
                Some(ground @ GroundItem::Map { item, .. })
                    if ground.definition() == definition && item.appearance_id != 0 =>
                {
                    Some(item.appearance_id)
                }
                _ => None,
            })
            .or_else(|| {
                self.entities.iter().find_map(|entity| match entity.detail {
                    oteryn_session::EntityDetail::ObjectWithAppearance {
                        item_definition_ref,
                        appearance_id,
                        ..
                    } if item_definition_ref == definition
                        && entity.position.floor == self.floor
                        && entity.position.x == tile.x
                        && entity.position.y == tile.y =>
                    {
                        Some(appearance_id.get())
                    }
                    _ => None,
                })
            })
            .unwrap_or(0)
    }
    /// The exact existing visible source, retained by portable drag prompts for revalidation.
    pub fn item_drag_binding(
        &self,
        tile: oteryn_renderer::TileCoord,
    ) -> Option<crate::play::GroundItem> {
        // The shell already captured the drawn actor; do not also drag an item underneath it.
        if self
            .creature_drag
            .source
            .is_some_and(|(source, _, _)| source == tile)
        {
            return None;
        }
        self.ground_items
            .iter()
            .rev()
            .filter(|t| t.tile == tile)
            .filter_map(|t| t.item)
            .filter(|item| item.floor() == self.floor)
            .chain(
                self.entities
                    .iter()
                    .rev()
                    .filter(|e| {
                        e.position.floor == self.floor
                            && e.position.x == tile.x
                            && e.position.y == tile.y
                    })
                    .filter_map(super::state::entity_item),
            )
            .find(|item| {
                super::super::feature_0014_container_tree::input::ground_handle(*item).is_some()
            })
    }
}
