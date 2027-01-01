//! Equipment and container slot grids.
use super::*;
use crate::bevy_shell::local_art::skin::slot_frame;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui::container_tree::pages::PageAction;

/// The places of the weapon and the shield among the equipment slots.
const WEAPON: usize = 4;
const SHIELD: usize = 5;

/// `onFreeCapacityChange`: thousands of ounces from 100000, whole ounces from 1000, tenths
/// from 100 and hundredths below; `free` counts hundredths.
fn free_capacity(free: u32) -> String {
    let decimals = |parts: u32, digits: usize| {
        let base = 10_u32.pow(u32::try_from(digits).unwrap_or(0));
        let text = format!("{}.{:0digits$}", parts / base, parts % base);
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    // The bounds of the reference are whole ounces, and the fraction counts: 999.5 is over 999.
    match free {
        9_999_901.. => format!("{}k", (free / 100_000).min(9999)),
        99_901.. => (free / 100).to_string(),
        9_901.. => decimals(free / 10, 1),
        _ => decimals(free, 2),
    }
}

/// The weapon a monk holds in both hands: a faint mirrored picture, never an item to take.
#[derive(Component)]
pub struct Mirrored;

fn mirror(commands: &mut Commands, cell: Entity, item: ItemEntry) {
    let icon = commands
        .spawn((
            Mirrored,
            ItemIcon(item),
            ImageNode {
                color: Color::NONE,
                ..default()
            },
            sheet::styled(
                "inventory.slot.mirror",
                Node {
                    position_type: PositionType::Absolute,
                    ..default()
                },
            ),
            bevy::ui::UiTransform::from_scale(Vec2::new(-1., 1.)),
            Pickable::IGNORE,
        ))
        .id();
    // Half of the slot's own colour over the picture shows it at half opacity.
    let veil = commands
        .spawn((
            sheet::styled(
                "inventory.slot.veil",
                Node {
                    position_type: PositionType::Absolute,
                    width: percent(100.),
                    height: percent(100.),
                    ..default()
                },
            ),
            sheet::background("inventory.slot.veil"),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(cell).add_children(&[icon, veil]);
}

pub(super) fn equipment_grid(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    snapshot: &Snapshot,
) {
    let soul = snapshot
        .soul
        .map_or_else(|| "—".to_owned(), |soul| soul.to_string());
    let cap = snapshot
        .inventory
        .capacity
        .map_or_else(|| "—".to_owned(), |capacity| free_capacity(capacity.free));
    let minimised = snapshot.widget.minimised;
    let size = if minimised { MINIMISED } else { EQUIPMENT };
    let area = commands
        .spawn((sheet::styled(
            "Equipment",
            Node {
                width: px(size.x),
                height: px(size.y),
                // Sidebar and HUD padding already contribute 5 of changeSize's 8 px.
                margin: UiRect {
                    left: px(3.),
                    top: px(TOP),
                    ..default()
                },
                flex_shrink: 0.,
                ..default()
            },
        ),))
        .id();
    commands.entity(parent).add_child(area);
    let toggle = corner(commands, px(0.), Val::Auto);
    commands.entity(area).add_child(toggle);
    art_button(
        commands,
        skins,
        toggle,
        WidgetButton::Minimise,
        if minimised {
            "inventory-maximise"
        } else {
            "inventory-minimise"
        },
        Vec2::splat(TOGGLE),
    );
    if minimised {
        let column = commands
            .spawn(sheet::styled(
                "equipment.minimised",
                Node {
                    margin: UiRect::left(px(TOGGLE + otui::COMBAT_GAP)),
                    ..default()
                },
            ))
            .id();
        commands.entity(area).add_child(column);
        stat_box(
            commands,
            skins,
            column,
            "soulAndCapacity",
            COMPACT_STATS,
            &[("Cap", &cap), ("Soul", &soul)],
        );
        let blessings = corner(commands, px(0.), Val::Auto);
        commands
            .entity(blessings)
            .entry::<Node>()
            .and_modify(|mut node| {
                // Keep the entire hit area within the collapsed panel.
                node.top = px((COMPACT_STATS.y + GAP).min(otui::SMALL - TOP - TOGGLE));
            });
        commands.entity(area).add_child(blessings);
        art_button(
            commands,
            skins,
            blessings,
            WidgetButton::Blessings,
            "inventory-blessings",
            Vec2::splat(TOGGLE),
        );
        return;
    }
    // Three columns as in the reference client: the side columns start below the buttons in
    // the top corners and end in the Soul and Cap boxes.
    let row = commands
        .spawn((
            sheet::styled(
                "equipment.row",
                Node {
                    align_items: AlignItems::FlexStart,
                    ..default()
                },
            ),
            // The row lies over the minimise button and must not take its clicks.
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(area).add_child(row);
    type Column<'a> = (&'a [usize], Option<(&'a str, &'a str)>);
    let columns: [Column; 3] = [
        // The wire's right hand is the weapon and stands left on screen; its left hand is the shield.
        (&[1, 4, 8], Some(("Soul", &soul))),
        (&[0, 3, 6, 7], None),
        (&[2, 5, 9], Some(("Cap", &cap))),
    ];
    for (indices, stat) in columns {
        let column = commands
            .spawn((
                sheet::styled(
                    "equipment.column",
                    Node {
                        width: px(CELL),
                        flex_direction: FlexDirection::Column,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(row).add_child(column);
        if stat.is_some() {
            let spacer = commands
                .spawn((
                    sheet::styled(
                        "equipment.spacer",
                        Node {
                            height: px(TOGGLE),
                            flex_shrink: 0.,
                            ..default()
                        },
                    ),
                    Pickable::IGNORE,
                ))
                .id();
            commands.entity(column).add_child(spacer);
        }
        for &index in indices {
            let Some(slot) = snapshot.slots.get(index) else {
                let empty = commands
                    .spawn((
                        sheet::styled(
                            "equipment.empty",
                            Node {
                                width: px(CELL),
                                height: px(CELL),
                                flex_shrink: 0.,
                                ..default()
                            },
                        ),
                        Pickable::IGNORE,
                    ))
                    .id();
                commands.entity(column).add_child(empty);
                continue;
            };
            let location = match slot.destination {
                ItemMoveDestination::Equipment(slot) => Location::Equipment(slot),
                _ => Location::Inventory,
            };
            let cell = slot_node(
                commands,
                skins,
                column,
                Slot {
                    generation: snapshot.generation,
                    location,
                    item: slot.item,
                    destination: slot.available.then_some(slot.destination),
                },
                snapshot.selection,
                SILHOUETTES.get(index).copied(),
            );
            commands
                .entity(cell)
                .try_insert(super::super::expiry::EquipmentCell);
            if index == SHIELD
                && snapshot.monk
                && slot.item.is_none()
                && let Some(weapon) = snapshot.slots.get(WEAPON).and_then(|slot| slot.item)
            {
                mirror(commands, cell, weapon);
            }
        }
        if let Some((caption, value)) = stat {
            stat_box(
                commands,
                skins,
                column,
                caption,
                STAT_BOX,
                &[(caption, value)],
            );
        }
    }
    // Blessings beside the minimise button, the store inbox in the top right corner.
    for (button, key, size, left, right) in [
        (
            WidgetButton::Blessings,
            "inventory-blessings",
            Vec2::splat(TOGGLE),
            px(TOGGLE + EQUIPMENT_GAP),
            Val::Auto,
        ),
        (
            WidgetButton::Purse,
            "inventory-purse",
            SMALL_BUTTON,
            Val::Auto,
            px(0.),
        ),
    ] {
        let holder = corner(commands, left, right);
        commands.entity(area).add_child(holder);
        art_button(commands, skins, holder, button, key, size);
    }
}

/// A holder pinned to the top of the equipment area.
fn corner(commands: &mut Commands, left: Val, right: Val) -> Entity {
    commands
        .spawn(sheet::styled(
            "equipment.corner",
            Node {
                position_type: PositionType::Absolute,
                left,
                right,
                ..default()
            },
        ))
        .id()
}

pub(super) const COLUMNS: usize = 4;
pub(super) const BACKPACK_ROWS: usize = 3;

pub(super) fn grid_height(rows: usize) -> f32 {
    rows as f32 * CELL + rows.saturating_sub(1) as f32 * GAP
}

#[allow(clippy::too_many_arguments)] // One bounded authoritative view is rendered without inventing a second model.
pub fn grid(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    location: Location,
    items: &[ItemEntry],
    capacity: usize,
    destination: Option<ItemMoveDestination>,
    selection: Option<Slot>,
) {
    let grid = commands
        .spawn(sheet::styled(
            "inventory.grid",
            Node {
                display: Display::Grid,
                grid_template_columns: RepeatedGridTrack::px(COLUMNS as u16, CELL),
                column_gap: px(GAP),
                row_gap: px(GAP),
                align_self: AlignSelf::Center,
                flex_shrink: 0.,
                ..default()
            },
        ))
        .id();
    commands.entity(parent).add_child(grid);
    for index in 0..capacity {
        // A container slot names its index; the drop sends it only in Manual Sort Mode.
        let destination = match destination {
            Some(ItemMoveDestination::Container(handle, offset)) => {
                Some(ItemMoveDestination::Container(
                    handle,
                    u32::try_from(index)
                        .ok()
                        .and_then(|index| offset.unwrap_or(0).checked_add(index)),
                ))
            }
            destination => destination,
        };
        slot_node(
            commands,
            skins,
            grid,
            Slot {
                generation,
                location,
                item: items.get(index).copied(),
                destination,
            },
            selection,
            None,
        );
    }
    if location == Location::Inventory {
        // The backpack's size is unknown until it is opened: an empty well takes a drop for the
        // backpack, never for a slot the server has not reported.
        let visible = capacity.div_ceil(COLUMNS).max(BACKPACK_ROWS) * COLUMNS;
        let destination = match destination {
            Some(ItemMoveDestination::Container(handle, _)) => {
                Some(ItemMoveDestination::Container(handle, None))
            }
            destination => destination,
        };
        for _ in capacity..visible {
            let well = slot_node(
                commands,
                skins,
                grid,
                Slot {
                    generation,
                    location,
                    item: None,
                    destination,
                },
                selection,
                None,
            );
            commands.entity(well).try_insert(Name::new("Backpack well"));
        }
    }
}

pub(super) fn slot_node(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    slot: Slot,
    selection: Option<Slot>,
    silhouette: Option<&'static str>,
) -> Entity {
    let selected = selection.is_some_and(|selected| {
        selected.item.is_some()
            && selected.item.map(|item| item.handle) == slot.item.map(|item| item.handle)
    });
    let entity = commands
        .spawn((
            slot,
            Button,
            crate::bevy_shell::primary_button::AnyMouseButton,
            slot_frame(&skins.inset),
            sheet::styled(
                "inventory.slot",
                Node {
                    width: px(CELL),
                    height: px(CELL),
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            BorderColor::all(if selected { Color::WHITE } else { Color::NONE }),
            bevy::picking::hover::Hovered::default(),
        ))
        .observe(actions::select)
        .observe(slot_click::click)
        .observe(actions::drag_start)
        .observe(actions::drag_drop)
        .id();
    commands.entity(parent).add_child(entity);
    if let Some(item) = slot.item {
        super::super::tooltips::attach(commands, skins, entity, item);
        commands
            .entity(entity)
            .try_insert(super::super::super::ItemDragSource {
                generation: slot.generation,
                item,
            });
        let icon = commands
            .spawn((
                ItemIcon(item),
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                sheet::styled("inventory.slot.picture", Node::default()),
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(entity).add_child(icon);
    } else if let Some(key) = silhouette {
        let art = super::super::super::art::fixed(commands, &skins.font, key, Vec2::splat(32.));
        commands.entity(art).try_insert(Pickable::IGNORE);
        commands.entity(entity).add_child(art);
    }
    entity
}

/// How many slots the window of `view` shows.
pub(super) fn shown_slots(
    view: &oteryn_session::container_tree::ContainerView,
    snapshot: &Snapshot,
) -> usize {
    let page = snapshot.containers.page(view);
    usize::from(page.map_or(view.capacity, |page| page.page_size.min(view.capacity)))
        .max(snapshot.containers.visible_rows(view).len())
}
/// A row inside a pane part that goes away with the next projection.
fn part_row(commands: &mut Commands, parent: Entity) -> Entity {
    let row = commands
        .spawn((
            Projection,
            sheet::styled(
                "inventory.part_row",
                Node {
                    align_items: AlignItems::Center,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    commands.entity(parent).add_child(row);
    row
}
/// The slots, centred in the window.
fn part_body(commands: &mut Commands, parent: Entity) -> Entity {
    let body = commands
        .spawn((
            Projection,
            sheet::styled(
                "inventory.part_body",
                Node {
                    width: percent(100.),
                    flex_direction: FlexDirection::Column,
                    flex_shrink: 0.,
                    ..default()
                },
            ),
        ))
        .id();
    commands.entity(parent).add_child(body);
    body
}
fn title_button(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    name: String,
    key: &'static str,
    bundle: impl Bundle,
) -> Entity {
    use super::super::super::art;
    let text = art::fallback(key);
    let button = art::styled(commands, &skins.font, key, text, "widget.title.button");
    commands.entity(button).try_insert((
        Name::new(name),
        sheet::Rule("widget.title.button"),
        Button,
        bundle,
    ));
    commands.entity(parent).add_child(button);
    button
}
/// The container's own picture, or the badge when the client has not seen its item.
fn title_picture(commands: &mut Commands, skins: &Skins, parent: Entity, item: Option<ItemEntry>) {
    let row = part_row(commands, parent);
    let picture = match item {
        Some(item) => commands
            .spawn((
                ItemIcon(item),
                ImageNode {
                    color: Color::NONE,
                    ..default()
                },
                sheet::styled("widget.title.icon", Node::default()),
            ))
            .id(),
        None => super::super::super::art::styled(
            commands,
            &skins.font,
            "widget-container",
            "C",
            "widget.title.icon",
        ),
    };
    commands.entity(picture).try_insert(Pickable::IGNORE);
    commands.entity(row).add_child(picture);
}

/// Fills the window of one open container (`containers.lua` `onContainerOpen`).
pub(super) fn container(
    commands: &mut Commands,
    skins: &Skins,
    panes: &mut Panes,
    view: &oteryn_session::container_tree::ContainerView,
    snapshot: &Snapshot,
    scene: &crate::scene::Scene,
) {
    let id = view.view_id;
    let (Some(icon), Some(tools), Some(close), Some(content), Some(pages)) = (
        panes.part(id, Part::Icon),
        panes.part(id, Part::Tools),
        panes.part(id, Part::Close),
        panes.part(id, Part::Content),
        panes.part(id, Part::Pages),
    ) else {
        return;
    };
    let page = snapshot.containers.page(view);
    let needs_refresh = snapshot.containers.page_needs_refresh(id);
    let window = snapshot.windows.get(&id);
    panes.title(
        id,
        presentation::title(view, window),
        snapshot.manual_sort && view.browse.is_none(),
    );
    title_picture(commands, skins, icon, window.and_then(|window| window.item));
    // A carried top-level container has no Up; one lying on the ground opens its tile's browse field.
    let carried = snapshot
        .inventory
        .inventory
        .iter()
        .flat_map(|inventory| {
            inventory
                .main_backpack
                .iter()
                .chain(inventory.equipment.iter().map(|equipped| &equipped.item))
        })
        .chain(snapshot.slots.iter().filter_map(|slot| slot.item.as_ref()))
        .any(|item| item.handle == view.container_handle);
    let up = if view.parent_handle.is_some() {
        Some(Control::Up {
            generation: snapshot.generation,
            view: id,
            handle: view.container_handle,
        })
    } else if snapshot.browse && view.browse.is_none() && !carried {
        Some(Control::GroundUp {
            generation: snapshot.generation,
            view: id,
            handle: view.container_handle,
        })
    } else {
        None
    };
    let row = part_row(commands, tools);
    if view.browse.is_none() {
        let menu = title_button(
            commands,
            skins,
            row,
            format!("inventory.container.{id}.menu"),
            "widget-menu",
            sort_menu::Launch {
                generation: snapshot.generation,
                view: id,
                handle: view.container_handle,
            },
        );
        commands.entity(menu).observe(sort_menu::open);
    }
    if let Some(up) = up {
        let up = title_button(
            commands,
            skins,
            row,
            format!("inventory.container.{id}.up"),
            "widget-up",
            up,
        );
        commands.entity(up).observe(super::super::activate);
    }
    let row = part_row(commands, close);
    let close = title_button(
        commands,
        skins,
        row,
        format!("inventory.container.{id}.close"),
        "widget-close",
        Control::Close {
            generation: snapshot.generation,
            view: id,
            handle: view.container_handle,
        },
    );
    commands.entity(close).observe(super::super::activate);
    let row = part_row(commands, pages);
    commands.entity(row).entry::<Node>().and_modify(|mut node| {
        node.width = percent(100.);
        node.justify_content = JustifyContent::Center;
        // The arrow of the scrollbar stands at the right end of this row.
        node.padding.right = px(otui::SCROLL_W);
    });
    if let Some(page) = page {
        page_controls(
            commands,
            skins,
            row,
            snapshot.generation,
            view,
            page,
            needs_refresh,
        );
    } else if let Some(page) = view.browse {
        presentation::browse_pages(commands, skins, row, snapshot.generation, view, page);
    }
    let mut entries = snapshot.containers.visible_rows(view).to_vec();
    if !snapshot.manual_sort && window.is_some_and(|window| window.containers_first) {
        entries.sort_by_key(|item| scene.container_flag(item.appearance_id) != Some(true));
    }
    let body = part_body(commands, content);
    grid(
        commands,
        skins,
        body,
        snapshot.generation,
        Location::Container {
            view: id,
            handle: view.container_handle,
        },
        &entries,
        shown_slots(view, snapshot),
        (!needs_refresh).then_some(match view.browse {
            // The window of a tile is no container: the server takes the item onto the tile.
            Some(field) => ItemMoveDestination::Ground(field.position),
            None => ItemMoveDestination::Container(
                view.container_handle,
                page.map(|page| u32::from(page.offset)),
            ),
        }),
        snapshot.selection,
    );
}

/// The opened corpse has a window of its own; the server takes no items into it.
pub fn corpse(
    commands: &mut Commands,
    skins: &Skins,
    panes: &mut Panes,
    snapshot: &Snapshot,
) -> Option<Shape> {
    let corpse = snapshot.containers.corpse()?;
    let handle = corpse.container_handle?;
    let icon = panes.part(CORPSE, Part::Icon)?;
    let close = panes.part(CORPSE, Part::Close)?;
    let content = panes.part(CORPSE, Part::Content)?;
    panes.title(CORPSE, tr!("Corpse").into(), false);
    title_picture(commands, skins, icon, None);
    let row = part_row(commands, close);
    let close = title_button(
        commands,
        skins,
        row,
        "inventory.corpse.close".into(),
        "widget-close",
        Control::CloseCorpse {
            generation: snapshot.generation,
            handle,
        },
    );
    commands.entity(close).observe(super::super::activate);
    let body = part_body(commands, content);
    grid(
        commands,
        skins,
        body,
        snapshot.generation,
        Location::Corpse(handle),
        &corpse.entries,
        corpse.entries.len(),
        None,
        snapshot.selection,
    );
    let rows = super::rows(corpse.entries.len());
    Some(Shape { filled: rows, rows })
}

#[derive(Component)]
struct PageButton {
    generation: u64,
    view: u8,
    handle: oteryn_session::ItemHandle,
    page: oteryn_session::container_tree::ContainerPage,
    action: PageAction,
}

fn page_controls(
    commands: &mut Commands,
    skins: &Skins,
    row: Entity,
    generation: u64,
    view: &oteryn_session::container_tree::ContainerView,
    page: oteryn_session::container_tree::ContainerPage,
    needs_refresh: bool,
) {
    let width = u16::from(page.page_size);
    let button = |action| PageButton {
        generation,
        view: view.view_id,
        handle: view.container_handle,
        page,
        action,
    };
    if needs_refresh {
        let entity = commands
            .spawn((
                Name::new("inventory.container.page.first"),
                source::button(skins.buttons.clone(), 100.),
                button(PageAction::First),
            ))
            .observe(activate_page)
            .with_child(source::button_caption(
                tr!("First page"),
                skins.font.clone(),
            ))
            .id();
        commands.entity(row).add_child(entity);
        return;
    }
    let [previous, next] = presentation::page_row(
        commands,
        skins,
        row,
        [page.offset / width + 1, page.total.div_ceil(width).max(1)],
    );
    for (holder, available, name, caption, action) in [
        (
            previous,
            page.offset > 0,
            "previous",
            "<",
            PageAction::Previous,
        ),
        (
            next,
            page.offset.saturating_add(width) < page.total,
            "next",
            ">",
            PageAction::Next,
        ),
    ] {
        if available {
            let entity = commands
                .spawn((
                    Name::new(format!("inventory.container.page.{name}")),
                    source::button(skins.buttons.clone(), 20.),
                    button(action),
                ))
                .observe(activate_page)
                .with_child(source::button_caption(caption, skins.font.clone()))
                .id();
            commands.entity(holder).add_child(entity);
        }
    }
}

fn activate_page(
    event: On<Activate>,
    guard: ModalGuard,
    buttons: Query<&PageButton>,
    owner: NonSend<HostOwner>,
) {
    if guard.allows(event.entity)
        && let Ok(button) = buttons.get(event.entity)
    {
        owner.request_container_page(
            button.generation,
            button.view,
            button.handle,
            button.page,
            button.action,
        );
    }
}
