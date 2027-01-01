//! Authoritative equipment and container presentation; the retained PlayLink owns all commands.
use super::super::{owner::HostOwner, ui::Skins};
use crate::bevy_shell::game_ui::modal::ModalGuard;
use bevy::{prelude::*, ui_widgets::Activate};
use oteryn_client_ui::inventory::movement::DragItem;
use oteryn_session::{ItemEntry, ItemMoveDestination, item_movement::EquipmentSlot};

mod actions;
mod amount;
mod bulk;
#[cfg(test)]
mod bulk_tests;
mod dialogs;
mod expiry;
mod extras;
#[cfg(test)]
mod manual_sort_tests;
mod presentation;
#[cfg(test)]
mod tests;
mod tooltips;
mod view;
mod world_drag;
pub(in crate::bevy_shell) use world_drag::ItemPointerCapture;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Location {
    Inventory,
    Corpse(oteryn_session::ItemHandle),
    Equipment(EquipmentSlot),
    Container {
        view: u8,
        handle: oteryn_session::ItemHandle,
    },
}
#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
struct Slot {
    generation: u64,
    location: Location,
    item: Option<ItemEntry>,
    destination: Option<ItemMoveDestination>,
}
impl Slot {
    /// A release on the cell the drag started from is not a move.
    fn holds_the_same_item(&self, other: &Slot) -> bool {
        self.location == other.location
            && self.item.map(|item| item.handle) == other.item.map(|item| item.handle)
    }
    fn current(&self, owner: &HostOwner) -> Option<Option<ItemEntry>> {
        if owner.generation() != self.generation || owner.modal_active() {
            return None;
        }
        let play = owner.play.as_ref()?;
        if play.link.server_modal_active() {
            return None;
        }
        match self.location {
            Location::Inventory => {
                let panel = play.link.inventory_panel();
                panel.inventory.as_ref()?;
                match self.item {
                    Some(item) => panel
                        .rows()
                        .into_iter()
                        .find(|entry| entry.handle == item.handle)
                        .map(Some),
                    None => Some(None),
                }
            }
            Location::Corpse(handle) => {
                let panel = play.link.container_panel();
                let corpse = panel
                    .corpse()
                    .filter(|corpse| corpse.container_handle == Some(handle))?;
                let item = self.item?;
                corpse
                    .entries
                    .iter()
                    .find(|entry| entry.handle == item.handle)
                    .copied()
                    .map(Some)
            }
            Location::Equipment(slot) => {
                let slots = play.link.equipment_slots();
                slots
                    .iter()
                    .find(|entry| {
                        entry.available && entry.destination == ItemMoveDestination::Equipment(slot)
                    })
                    .map(|entry| entry.item)
            }
            Location::Container { view, handle } => {
                let panel = play.link.container_panel();
                let container = panel
                    .views
                    .as_ref()?
                    .views
                    .iter()
                    .find(|entry| entry.view_id == view && entry.container_handle == handle)?;
                if let Some(page) = panel.page(container)
                    && let Some(ItemMoveDestination::Container(_, Some(index))) = self.destination
                    && (panel.page_needs_refresh(view)
                        || !(u32::from(page.offset)
                            ..u32::from(page.offset) + u32::from(page.page_size))
                            .contains(&index))
                {
                    return None;
                }
                match self.item {
                    Some(item) => panel
                        .visible_rows(container)
                        .iter()
                        .find(|entry| entry.handle == item.handle)
                        .copied()
                        .map(Some),
                    None => Some(None),
                }
            }
        }
    }
    fn offers_quick_loot(&self, play: &super::super::owner::ActivePlay) -> bool {
        matches!(self.location, Location::Corpse(_)) && play.view.quick_loot_available(&play.link)
    }
    fn parent_container(
        &self,
        panel: &oteryn_client_ui::container_tree::ContainerPanel,
    ) -> Option<oteryn_session::ItemHandle> {
        let Location::Container { view, handle } = self.location else {
            return None;
        };
        panel
            .views
            .as_ref()?
            .views
            .iter()
            .find(|entry| entry.view_id == view && entry.container_handle == handle)?
            .parent_handle
    }
    fn current_item(&self, owner: &HostOwner) -> Option<ItemEntry> {
        let current = self.current(owner)??;
        let old = self.item?;
        (current.handle == old.handle
            && current.item_definition_ref == old.item_definition_ref
            && current.sub_type == old.sub_type)
            .then_some(current)
    }
    fn drag(&self, owner: &HostOwner) -> Option<DragItem> {
        let item = self.current_item(owner)?;
        // The backpack equipment cell is a container destination, not a movable backpack.
        if self.location == Location::Inventory
            && self.destination == Some(ItemMoveDestination::MainBackpack)
            && owner
                .play
                .as_ref()
                .and_then(|play| play.link.inventory_panel().inventory)
                .and_then(|inventory| inventory.main_backpack)
                .is_some_and(|backpack| backpack.handle == item.handle)
        {
            return None;
        }
        Some(DragItem {
            equipped: matches!(self.location, Location::Equipment(_)),
            handle: item.handle,
            count: item.count.get(),
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Prompt {
    generation: u64,
    item: DragItem,
    destination: ItemMoveDestination,
}
#[derive(Resource, Default)]
pub(super) struct InventoryUi {
    windows: std::collections::BTreeMap<u8, presentation::Window>,
    selection: Option<Slot>,
    menu: Option<(Slot, Vec2)>,
    split_count: u32,
    split_text: Option<String>,
    split_feedback: String,
    split_entry: Option<ItemEntry>,
    pending_amount_confirm: Option<Prompt>,
    dragged: Option<Slot>,
    prompt: Option<Prompt>,
    ground_source: Option<world_drag::GroundSource>,
}
impl InventoryUi {
    pub(super) fn containers_first(&self, view: u8, handle: oteryn_session::ItemHandle) -> bool {
        self.windows
            .get(&view)
            .is_some_and(|window| window.handle == handle && window.containers_first)
    }
}
#[derive(Component, Clone, Copy)]
enum Control {
    Open(Slot),
    OpenSeparate(Slot),
    MoveUp(Slot, oteryn_session::ItemHandle),
    /// Offer the item to the player clicked next.
    TradeWith(Slot),
    Context(Slot, oteryn_client_ui::world_interaction::menu::Action),
    QuickLoot(Slot),
    Rotate(Slot),
    /// Edit the text of a writable item (letter, book, label) in the writing window.
    Write(Slot),
    /// Inspect a timed item, then use or repair it in the timed item window.
    Timed(Slot),
    Stow(Slot),
    StowMatching(Slot),
    StowContents(Slot),
    /// Add the item to the active Loot List, or remove it when the row found it listed.
    LootList(Slot, bool),
    InspectItem(Slot),
    ManageContainers(Slot),
    Cyclopedia(Slot),
    Proficiency(Slot),
    Up {
        generation: u64,
        view: u8,
        handle: oteryn_session::ItemHandle,
    },
    /// Up from a ground container: the session opens that tile's browse field.
    GroundUp {
        generation: u64,
        view: u8,
        handle: oteryn_session::ItemHandle,
    },
    Close {
        generation: u64,
        view: u8,
        handle: oteryn_session::ItemHandle,
    },
    CloseCorpse {
        generation: u64,
        handle: oteryn_session::ItemHandle,
    },
    Count(Prompt, i32),
    All(Prompt),
    Confirm(Prompt),
    Cancel {
        generation: u64,
        prompt: Option<Prompt>,
    },
}

pub(super) fn install(app: &mut App) {
    app.init_resource::<InventoryUi>().add_systems(
        Update,
        (
            actions::escape.after(crate::bevy_shell::input::route),
            view::project,
        )
            .chain(),
    );
    app.init_resource::<tooltips::HoverTarget>()
        .init_resource::<UiScale>()
        .add_systems(
            Update,
            (tooltips::hover, tooltips::project)
                .chain()
                .after(view::project),
        );
    app.add_systems(Update, expiry::project.after(view::project));
    amount::install(app);
    bulk::install(app);
    world_drag::install(app);
}
/// Minimal real state for raw-input caller fixtures; production always installs the full module.
#[cfg(test)]
pub(in crate::bevy_shell) fn initialize_item_pointer_test_state(app: &mut App) {
    app.init_resource::<InventoryUi>()
        .init_resource::<world_drag::Gesture>()
        .init_resource::<bevy::diagnostic::FrameCount>();
}

fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&Control>,
    fields: Query<(&amount::Field, &bevy::text::EditableText)>,
    owner: NonSend<HostOwner>,
    mut ui: ResMut<InventoryUi>,
) {
    if !guard.allows(event.entity) {
        return;
    }
    if let Ok(control) = controls.get(event.entity) {
        if let Control::Confirm(prompt) = *control
            && amount::prepare_confirm(prompt, &fields, &owner, &mut ui)
        {
            return;
        }
        actions::choose(*control, &owner, &mut ui);
    }
}

/// Action-bar assignments accept only an item still carried by this admitted session.
pub(super) fn current_drag_item(
    owner: &HostOwner,
    source: super::ItemDragSource,
) -> Option<ItemEntry> {
    if owner.generation() != source.generation || owner.modal_active() {
        return None;
    }
    let play = owner.play.as_ref()?;
    if play.link.server_modal_active() {
        return None;
    }
    carried_items(&play.link).into_iter().find(|item| {
        item.handle == source.item.handle
            && item.item_definition_ref == source.item.item_definition_ref
            && item.sub_type == source.item.sub_type
    })
}

/// Every item this session carries: the backpack, its entries, equipment and open containers.
pub(super) fn carried_items(link: &crate::play::PlayLink) -> Vec<ItemEntry> {
    let inventory = link.inventory_panel();
    let containers = link.container_panel();
    inventory
        .inventory
        .iter()
        .flat_map(|inventory| {
            inventory
                .main_backpack
                .iter()
                .chain(&inventory.entries)
                .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
        })
        .chain(
            containers
                .views
                .iter()
                .flat_map(|views| &views.views)
                .flat_map(|view| &view.entries),
        )
        .copied()
        .collect()
}

use super::super::controls::ContainerTool;
use bevy::ui::InteractionDisabled;
#[derive(Clone, PartialEq, Eq)]
pub(super) enum ToolSnapshot {
    Browse(oteryn_client_ui::browse_field::BrowseFieldPanel),
    Search(oteryn_client_ui::depot_search::DepotSearchPanel),
    Sort(
        oteryn_client_ui::container_sort::Panel,
        Box<oteryn_client_ui::container_tree::ContainerPanel>,
        oteryn_client_ui::container_manual_sort::ManualSort,
    ),
}
impl ToolSnapshot {
    pub(super) fn read(link: &crate::play::PlayLink, tool: ContainerTool) -> Option<Self> {
        Some(match tool {
            ContainerTool::BrowseField => Self::Browse(link.browse_field_panel()),
            ContainerTool::Depot => return None,
            ContainerTool::Search => Self::Search(link.depot_search_panel()),
            ContainerTool::Sort => Self::Sort(
                link.container_sort_panel(),
                Box::new(link.container_panel()),
                link.container_manual_sort_mode(),
            ),
        })
    }
    pub(super) fn ready(&self) -> bool {
        match self {
            Self::Browse(panel) => panel.selected && !panel.pending,
            Self::Search(panel) => panel.selected && !panel.pending,
            Self::Sort(panel, ..) => panel.selected && !panel.pending,
        }
    }
    pub(super) fn text(&self) -> String {
        match self {
            Self::Browse(panel) => oteryn_client_ui::browse_field::panel_text(panel),
            Self::Search(panel) => oteryn_client_ui::depot_search::panel_text(panel),
            Self::Sort(panel, ..) => oteryn_client_ui::container_sort::panel_text(panel),
        }
    }
}
#[derive(Component)]
pub(super) struct ContainerToolLaunch {
    pub generation: u64,
    pub view: u8,
    pub handle: oteryn_session::ItemHandle,
}
pub(super) fn launch_container_tool(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<(&ContainerToolLaunch, Has<InteractionDisabled>)>,
    mut owner: NonSendMut<HostOwner>,
) {
    if guard.allows(event.entity)
        && let Ok((control, false)) = controls.get(event.entity)
        && control.generation == owner.generation()
    {
        owner.request_container_tool(
            ContainerTool::Sort,
            None,
            Some((control.view, control.handle)),
        );
    }
}
