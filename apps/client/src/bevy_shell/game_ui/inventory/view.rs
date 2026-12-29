use super::super::hud_panes::containers::{CORPSE, ContainerPanes, ContainerPart, Part, Shape};
use super::super::{GameRegions, ItemIcon};
use super::dialogs::context;
use super::extras::ItemExtras;
use super::*;
use bevy::ui_widgets::Button;
use oteryn_client_ui_bevy as source;

#[derive(PartialEq)]
struct Snapshot {
    generation: u64,
    preview: bool,
    inventory: oteryn_client_ui::inventory::InventoryPanel,
    containers: oteryn_client_ui::container_tree::ContainerPanel,
    slots: Vec<oteryn_client_ui::equipment::Slot>,
    movement: oteryn_client_ui::inventory::movement::Movement,
    selection: Option<Slot>,
    menu: Option<(Slot, Vec2)>,
    world_feedback: Option<String>,
    sort_available: bool,
    windows: std::collections::BTreeMap<u8, presentation::Window>,
    browse: bool,
    browse_feedback: Option<String>,
    /// The soul points of the status widget's vitals and the inventory widget state.
    soul: Option<u32>,
    widget: super::super::hud::EquipmentWidget,
    /// The writing (115) and timed item (39) windows the item menu can open.
    write: bool,
    timed: bool,
    quick_loot: bool,
    rotate: bool,
    more: ItemExtras,
    /// Tibia Global's Manual Sort Mode: orange container titles, and drops name their slot.
    manual_sort: bool,
}
#[derive(Component)]
pub(super) struct Projection;
#[derive(Component)]
pub(super) struct BackpackViewport;
#[derive(Default)]
pub(super) struct ProjectionState(Option<Snapshot>);

/// The container panes of the sidebars, which the projection fills.
#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct Panes<'w, 's> {
    open: Option<ResMut<'w, ContainerPanes>>,
    parts: Query<'w, 's, (Entity, &'static ContainerPart)>,
    titles: Query<'w, 's, (&'static mut Text, &'static mut TextColor), With<ContainerPart>>,
    scrolls: Query<
        'w,
        's,
        &'static mut ScrollPosition,
        (With<ContainerPart>, Without<BackpackViewport>),
    >,
}
impl Panes<'_, '_> {
    fn show(&mut self, open: ContainerPanes) {
        if let Some(panes) = &mut self.open
            && **panes != open
        {
            **panes = open;
        }
    }
    fn part(&self, view: u8, part: Part) -> Option<Entity> {
        self.parts
            .iter()
            .find_map(|(entity, at)| (*at == ContainerPart(view, part)).then_some(entity))
    }
    /// Names the window; container names are orange while Manual Sort Mode is on.
    fn title(&mut self, view: u8, title: String, manual_sort: bool) {
        let color = if manual_sort {
            let [r, g, b] = oteryn_client_ui::container_manual_sort::ACTIVE_TITLE_RGB;
            Color::srgb_u8(r, g, b)
        } else {
            Color::srgb_u8(224, 222, 216)
        };
        if let Some(entity) = self.part(view, Part::Title)
            && let Ok((mut text, mut tint)) = self.titles.get_mut(entity)
        {
            text.0 = title;
            tint.0 = color;
        }
    }
    /// Another container or page is another list and starts at the top.
    fn to_top(&mut self, view: u8) {
        if let Some(entity) = self.part(view, Part::Body)
            && let Ok(mut scroll) = self.scrolls.get_mut(entity)
        {
            scroll.0 = Vec2::ZERO;
        }
    }
}

// The projection reads independent retained regions and slot decorations.
#[allow(clippy::too_many_arguments)]
pub(super) fn project(
    mut commands: Commands,
    #[cfg(feature = "live-ui")] preview: Option<Res<crate::bevy_shell::hud_preview::Preview>>,
    owner: NonSend<HostOwner>,
    skins: Res<Skins>,
    regions: Res<GameRegions>,
    mut ui: ResMut<InventoryUi>,
    widget: Option<Res<super::super::hud::EquipmentWidget>>,
    mut previous: Local<ProjectionState>,
    roots: Query<Entity, With<Projection>>,
    mut cells: Query<(&Slot, &mut BorderColor)>,
    mut panes: Panes,
    backpack_scroll: Query<&ScrollPosition, With<BackpackViewport>>,
) {
    let Some(play) = &owner.play else {
        for entity in &roots {
            commands.entity(entity).despawn();
        }
        previous.0 = None;
        *ui = InventoryUi::default();
        panes.show(ContainerPanes::default());
        return;
    };
    // Retain picking identities during a gesture; refresh the authoritative stack again on drop.
    if ui
        .dragged
        .is_some_and(|slot| slot.current_item(&owner).is_some())
    {
        return;
    }
    if ui
        .selection
        .is_some_and(|slot| slot.current_item(&owner).is_none())
    {
        ui.selection = None;
    }
    if ui
        .menu
        .is_some_and(|(slot, _)| slot.current_item(&owner).is_none())
    {
        ui.menu = None;
    }
    let movement = play.link.item_movement();
    if movement.prompt.is_none() && movement.dragged.is_none() {
        ui.ground_source = None;
    }
    let prompt = movement.prompt.map(|(item, destination)| Prompt {
        generation: owner.generation(),
        item,
        destination,
    });
    // A stow asks for its amount in the same window; a move and a lost item end it.
    if ui.stow.is_some_and(|stow| {
        prompt.is_some()
            || stow.generation != owner.generation()
            || super::amount::source_entry(&owner, stow).is_none()
    }) {
        ui.stow = None;
    }
    let prompt = prompt.or(ui.stow);
    if ui.prompt != prompt {
        ui.prompt = prompt;
        ui.split_count = prompt.map_or(0, |prompt| prompt.item.count.min(100));
        ui.split_text = prompt.map(|prompt| prompt.item.count.min(100).to_string());
        ui.split_entry = prompt.and_then(|prompt| super::amount::source_entry(&owner, prompt));
        ui.split_feedback.clear();
        ui.pending_amount_confirm = None;
    }
    let generation = owner.generation();
    if previous.0.as_ref().map(|snapshot| snapshot.generation) != Some(generation) {
        ui.windows.clear();
    }
    play.link.container_refresh_pages();
    let containers = play.link.container_panel();
    presentation::retain(&mut ui, &owner, containers.views.as_ref());
    // The picture in a window's title is the container's own item, seen where it was opened from.
    let before = previous
        .0
        .as_ref()
        .filter(|old| old.generation == generation)
        .map(|old| &old.containers);
    for window in ui.windows.values_mut() {
        if window.item.is_none() {
            window.item = known_item(window.handle, play, &containers, before);
        }
    }
    let browse = play.link.browse_field_panel();
    #[cfg(feature = "live-ui")]
    let preview = preview.is_some() && play.view.preference_character().is_none();
    #[cfg(not(feature = "live-ui"))]
    let preview = false;
    let snapshot = Snapshot {
        preview,
        generation: owner.generation(),
        inventory: play.link.inventory_panel(),
        containers,
        windows: ui.windows.clone(),
        browse: browse.selected,
        browse_feedback: browse.feedback,
        soul: play
            .link
            .actor_vitals()
            .map(|vitals| vitals.soul)
            .or(preview.then_some(100)),
        widget: widget.as_deref().copied().unwrap_or_default(),
        write: play.link.mail_panel().selected,
        timed: play.link.timed_item_panel().selected,
        quick_loot: ui
            .menu
            .is_some_and(|(slot, _)| slot.offers_quick_loot(play)),
        rotate: ui
            .menu
            .is_some_and(|(slot, _)| super::actions::can_rotate(slot, &owner)),
        more: ui.menu.map_or_else(ItemExtras::default, |(slot, _)| {
            ItemExtras::of(slot, &owner)
        }),
        slots: play.link.equipment_slots(),
        movement,
        selection: ui.selection,
        menu: ui.menu,
        world_feedback: play.link.world_context_feedback(),
        sort_available: play.link.container_sort_panel().selected,
        manual_sort: play.link.container_manual_sort_active(),
    };
    // Selection changes decoration, not the pointer identities used for double clicks.
    for (slot, mut border) in &mut cells {
        *border = BorderColor::all(
            if snapshot.selection.is_some_and(|selected| {
                selected.item.is_some()
                    && selected.item.map(|item| item.handle) == slot.item.map(|item| item.handle)
            }) {
                Color::WHITE
            } else {
                Color::NONE
            },
        );
    }
    if previous.0.as_ref().is_some_and(|old| {
        old.generation == snapshot.generation
            && old.inventory.inventory == snapshot.inventory.inventory
            && old.inventory.capacity == snapshot.inventory.capacity
            && old.containers.views == snapshot.containers.views
            && old.containers.same_pages(&snapshot.containers)
            && old.containers.corpse() == snapshot.containers.corpse()
            && old.containers.feedback == snapshot.containers.feedback
            && old.slots == snapshot.slots
            && old.movement == snapshot.movement
            && old.menu == snapshot.menu
            && old.world_feedback == snapshot.world_feedback
            && old.sort_available == snapshot.sort_available
            && old.windows == snapshot.windows
            && old.browse == snapshot.browse
            && old.browse_feedback == snapshot.browse_feedback
            && old.preview == snapshot.preview
            && old.soul == snapshot.soul
            && old.widget == snapshot.widget
            && old.write == snapshot.write
            && old.timed == snapshot.timed
            && old.quick_loot == snapshot.quick_loot
            && old.rotate == snapshot.rotate
            && old.more == snapshot.more
            && old.manual_sort == snapshot.manual_sort
    }) {
        previous.0 = Some(snapshot);
        return;
    }
    for view in snapshot
        .containers
        .views
        .iter()
        .flat_map(|views| &views.views)
    {
        let same = previous
            .0
            .as_ref()
            .filter(|old| old.generation == snapshot.generation)
            .is_some_and(|old| {
                old.containers
                    .views
                    .iter()
                    .flat_map(|views| &views.views)
                    .any(|other| {
                        other.view_id == view.view_id
                            && other.container_handle == view.container_handle
                            && presentation::page_offset(&old.containers, other)
                                == presentation::page_offset(&snapshot.containers, view)
                    })
            });
        if !same {
            panes.to_top(view.view_id);
        }
    }
    for entity in &roots {
        commands.entity(entity).despawn();
    }
    let equipment = commands
        .spawn((
            Projection,
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                row_gap: px(2.),
                ..default()
            },
        ))
        .id();
    commands.entity(regions.equipment).add_child(equipment);
    equipment_grid(&mut commands, &skins, equipment, &snapshot);
    if !snapshot.preview && snapshot.inventory.inventory.is_none() {
        label(&mut commands, &skins, equipment, "Inventory unavailable");
    }
    let mut fallback = false;
    // The initial main-backpack snapshot remains usable before a container view is opened.
    if let Some(inventory) = &snapshot.inventory.inventory {
        let open = inventory.main_backpack.is_some_and(|backpack| {
            snapshot.containers.views.as_ref().is_some_and(|views| {
                views
                    .views
                    .iter()
                    .any(|view| view.container_handle == backpack.handle)
            })
        });
        if !open && !inventory.entries.is_empty() {
            fallback = true;
            let panel = panel(
                &mut commands,
                &skins,
                regions.containers,
                crate::bevy_shell::gameplay_dialogs::popup::context_caption("Backpack", "Plecak"),
            );
            // Keep the title fixed while scrolling. The snapshot reports items, not capacity.
            let rows = inventory.entries.len().div_ceil(slots::COLUMNS);
            let height = slots::grid_height(slots::BACKPACK_ROWS);
            let offset = previous
                .0
                .as_ref()
                .filter(|old| old.generation == snapshot.generation)
                .and_then(|old| old.inventory.inventory.as_ref())
                .filter(|old| {
                    old.main_backpack.map(|item| item.handle)
                        == inventory.main_backpack.map(|item| item.handle)
                })
                .and_then(|_| backpack_scroll.iter().next())
                .map_or(0., |scroll| scroll.0.y)
                .clamp(0., (slots::grid_height(rows) - height).max(0.));
            let viewport = commands
                .spawn((
                    BackpackViewport,
                    Node {
                        width: percent(100.),
                        height: px(height),
                        flex_direction: FlexDirection::Column,
                        flex_shrink: 0.,
                        overflow: Overflow::scroll_y(),
                        ..default()
                    },
                    bevy::ui_widgets::ScrollArea,
                    ScrollPosition(Vec2::new(0., offset)),
                ))
                .id();
            commands.entity(panel).add_child(viewport);
            // In Manual Sort Mode the main backpack is named by its handle, so a slot drop sends
            // the slot (capability 510); otherwise it is the main backpack as before.
            let destination = match inventory.main_backpack {
                Some(backpack) if snapshot.manual_sort => {
                    ItemMoveDestination::Container(backpack.handle, None)
                }
                _ => ItemMoveDestination::MainBackpack,
            };
            grid(
                &mut commands,
                &skins,
                viewport,
                snapshot.generation,
                Location::Inventory,
                &inventory.entries,
                inventory.entries.len(),
                Some(destination),
                snapshot.selection,
            );
        }
    }
    let mut open = ContainerPanes::default();
    for view in snapshot
        .containers
        .views
        .iter()
        .flat_map(|views| &views.views)
    {
        container(
            &mut commands,
            &skins,
            &mut panes,
            view,
            &snapshot,
            play.view.scene(),
        );
        open.views.insert(
            view.view_id,
            Shape {
                filled: snapshot
                    .windows
                    .get(&view.view_id)
                    .map_or(1, |window| window.filled),
                rows: rows(slots::shown_slots(view, &snapshot)),
            },
        );
    }
    if let Some(shape) = slots::corpse(&mut commands, &skins, &mut panes, &snapshot) {
        open.views.insert(CORPSE, shape);
    }
    open.idle = !open.views.is_empty() && !fallback;
    panes.show(open);
    if let Some(message) = snapshot.containers.feedback.or(snapshot.movement.feedback) {
        label(&mut commands, &skins, equipment, message);
    }
    if let Some(message) = &snapshot.browse_feedback {
        label(&mut commands, &skins, equipment, message);
    }
    if let Some(message) = &snapshot.world_feedback {
        label(&mut commands, &skins, equipment, message);
    }
    if snapshot.movement.pending {
        label(&mut commands, &skins, equipment, "Moving item…");
    }
    if let Some((slot, position)) = snapshot.menu {
        context(
            &mut commands,
            &skins,
            slot,
            position,
            (snapshot.write, snapshot.timed, snapshot.quick_loot),
            slot.parent_container(&snapshot.containers),
            (snapshot.rotate, snapshot.more),
        );
    }
    previous.0 = Some(snapshot);
}
fn rows(slots: usize) -> u8 {
    u8::try_from(slots.div_ceil(slots::COLUMNS))
        .unwrap_or(u8::MAX)
        .max(1)
}
/// The item with this handle in the inventory, the open containers or those open a moment ago.
fn known_item(
    handle: oteryn_session::ItemHandle,
    play: &crate::bevy_shell::owner::ActivePlay,
    now: &oteryn_client_ui::container_tree::ContainerPanel,
    before: Option<&oteryn_client_ui::container_tree::ContainerPanel>,
) -> Option<ItemEntry> {
    carried_items(&play.link)
        .into_iter()
        .chain(
            play.link
                .equipment_slots()
                .iter()
                .filter_map(|slot| slot.item),
        )
        .chain([Some(now), before].into_iter().flatten().flat_map(|panel| {
            panel
                .corpse()
                .into_iter()
                .flat_map(|corpse| corpse.entries.iter().copied())
                .chain(
                    panel
                        .views
                        .iter()
                        .flat_map(|views| &views.views)
                        .flat_map(|view| view.entries.iter().copied()),
                )
                .collect::<Vec<_>>()
        }))
        .find(|item| item.handle == handle)
}
fn panel(commands: &mut Commands, skins: &Skins, parent: Entity, title: &str) -> Entity {
    let entity = commands
        .spawn((
            Projection,
            crate::bevy_shell::game_ui::install::dialog_frame(skins.frame.clone()),
            Node {
                width: percent(100.),
                flex_direction: FlexDirection::Column,
                flex_shrink: 0.,
                padding: UiRect::all(px(3.)),
                row_gap: px(3.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
    let title = commands
        .spawn((
            source::text(title, source::font(skins.font.clone(), false)),
            Node {
                height: px(14.),
                ..default()
            },
        ))
        .try_insert(TextColor(source::TEXT_COLOR))
        .id();
    commands.entity(entity).add_child(title);
    entity
}
pub(super) fn label(commands: &mut Commands, skins: &Skins, parent: Entity, text: &str) {
    let entity = commands
        .spawn(source::text(text, source::font(skins.font.clone(), true)))
        .try_insert((
            TextLayout::default(),
            Node {
                max_width: percent(100.),
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(entity);
}
// OTClient inventory.otui. Both compact rows share the posture controls' height.
use crate::bevy_shell::game_ui::otui;
const TOP: f32 = 5.;
const CELL: f32 = 34.;
const GAP: f32 = 3.;
const EQUIPMENT_GAP: f32 = 2.;
const TOGGLE: f32 = 12.;
const EQUIPMENT: Vec2 = Vec2::new(
    3. * CELL + 2. * EQUIPMENT_GAP,
    4. * CELL + 3. * EQUIPMENT_GAP,
);
const COMPACT_STATS: Vec2 = Vec2::new(30., 2. * otui::COMBAT + otui::COMBAT_GAP);
const MINIMISED: Vec2 = Vec2::new(TOGGLE + otui::COMBAT_GAP + COMPACT_STATS.x, COMPACT_STATS.y);
// The side slots start below the toggle. Both boxes end flush with the boots.
const STAT_BOX: Vec2 = Vec2::new(CELL, CELL - TOGGLE - EQUIPMENT_GAP);
const SMALL_BUTTON: Vec2 = Vec2::new(CELL, TOGGLE);
/// The silhouette of each equipment slot, in the order of the equipment slot list.
/// The hand pictures are named by their side of the screen: the left one is the weapon.
const SILHOUETTES: [&str; 10] = [
    "slot-head",
    "slot-necklace",
    "slot-backpack",
    "slot-armor",
    "slot-left-hand",
    "slot-right-hand",
    "slot-legs",
    "slot-feet",
    "slot-ring",
    "slot-ammo",
];
/// A button of the inventory widget.
#[derive(Component, Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum WidgetButton {
    Minimise,
    Blessings,
    Purse,
}
fn widget_button(
    event: On<bevy::ui_widgets::Activate>,
    buttons: Query<&WidgetButton>,
    guard: super::super::modal::ModalGuard,
    owner: NonSend<HostOwner>,
    widget: Option<ResMut<super::super::hud::EquipmentWidget>>,
) {
    if !guard.allows(event.entity) || owner.modal_active() {
        return;
    }
    let (Ok(button), Some(mut widget)) = (buttons.get(event.entity), widget) else {
        return;
    };
    match button {
        WidgetButton::Minimise => widget.minimised = !widget.minimised,
        WidgetButton::Blessings => {
            widget.blessings = !widget.blessings;
            if let Some(play) = &owner.play {
                play.link.blessings_set_open(widget.blessings);
            }
        }
        WidgetButton::Purse => {
            if let Some(play) = &owner.play {
                play.link.store_inbox_set_open(true);
            }
        }
    }
}
fn art_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    button: WidgetButton,
    key: &'static str,
    size: Vec2,
) {
    let slot = super::super::art::fixed(commands, &skins.font, key, size);
    commands
        .entity(slot)
        .try_insert((button, Button))
        .observe(widget_button);
    commands.entity(parent).add_child(slot);
}
/// Expanded stats use separate boxes. offPanel has a single soulAndCapacity frame.
fn stat_box(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    name: &str,
    size: Vec2,
    lines: &[(&str, &str)],
) {
    let entity = commands
        .spawn((
            Name::new(name.to_owned()),
            source::frame(skins.inset.clone(), [1.; 4]),
            Node {
                width: px(size.x),
                height: px(size.y),
                overflow: Overflow::clip(),
                flex_shrink: 0.,
                flex_direction: FlexDirection::Column,
                align_items: AlignItems::Center,
                justify_content: JustifyContent::Center,
                ..default()
            },
            Pickable::IGNORE,
        ))
        .id();
    use crate::bevy_shell::gameplay_dialogs::popup::context_caption;
    let line_height = size.y / (2 * lines.len()) as f32;
    for &(caption, value) in lines {
        let caption = match caption {
            "Soul" => context_caption("Soul", "Dusza"),
            "Cap" => context_caption("Cap", "Udźw."),
            other => other,
        };
        let caption = commands
            .spawn(source::text(
                caption,
                source::font(skins.font.clone(), true),
            ))
            .try_insert(bevy::text::LineHeight::Px(line_height))
            .id();
        let value = commands
            .spawn(source::text(value, source::font(skins.font.clone(), true)))
            .try_insert(bevy::text::LineHeight::Px(line_height))
            .id();
        commands.entity(entity).add_children(&[caption, value]);
    }
    commands.entity(parent).add_child(entity);
}
mod slots;
use slots::{container, equipment_grid, grid};
