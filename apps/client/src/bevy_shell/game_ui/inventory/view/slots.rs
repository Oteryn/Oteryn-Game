//! Equipment and container slot grids.
use super::*;
use oteryn_client_ui::container_tree::pages::PageAction;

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
        .map_or_else(|| "—".to_owned(), |capacity| capacity.free_oz().to_string());
    let minimised = snapshot.widget.minimised;
    let size = if minimised { MINIMISED } else { EQUIPMENT };
    let area = commands
        .spawn((
            Name::new("Equipment"),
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
        ))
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
            .spawn(Node {
                margin: UiRect::left(px(TOGGLE + otui::COMBAT_GAP)),
                ..default()
            })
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
            Name::new("equipment.row"),
            Node {
                width: px(EQUIPMENT.x),
                column_gap: px(EQUIPMENT_GAP),
                align_items: AlignItems::FlexStart,
                ..default()
            },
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
                Name::new("equipment.column"),
                Node {
                    width: px(CELL),
                    flex_direction: FlexDirection::Column,
                    row_gap: px(EQUIPMENT_GAP),
                    ..default()
                },
                Pickable::IGNORE,
            ))
            .id();
        commands.entity(row).add_child(column);
        if stat.is_some() {
            let spacer = commands
                .spawn((
                    Node {
                        height: px(TOGGLE),
                        flex_shrink: 0.,
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .id();
            commands.entity(column).add_child(spacer);
        }
        for &index in indices {
            let Some(slot) = snapshot.slots.get(index) else {
                let empty = commands
                    .spawn((
                        Node {
                            width: px(CELL),
                            height: px(CELL),
                            flex_shrink: 0.,
                            ..default()
                        },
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
        .spawn(Node {
            position_type: PositionType::Absolute,
            left,
            right,
            top: px(0.),
            ..default()
        })
        .id()
}

pub(super) const COLUMNS: usize = 4;
pub(super) const BACKPACK_ROWS: usize = 3;

pub(super) fn grid_height(rows: usize) -> f32 {
    rows as f32 * CELL + rows.saturating_sub(1) as f32 * GAP
}

#[allow(clippy::too_many_arguments)] // One bounded authoritative view is rendered without inventing a second model.
pub(super) fn grid(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    generation: u64,
    location: Location,
    items: &[ItemEntry],
    capacity: usize,
    destination: Option<ItemMoveDestination>,
    locked: bool,
    selection: Option<Slot>,
) {
    let grid = commands
        .spawn(Node {
            display: Display::Grid,
            grid_template_columns: RepeatedGridTrack::px(COLUMNS as u16, CELL),
            column_gap: px(GAP),
            row_gap: px(GAP),
            align_self: AlignSelf::Center,
            flex_shrink: 0.,
            ..default()
        })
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
        let cell = slot_node(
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
        if locked {
            commands
                .entity(cell)
                .try_insert(BorderColor::all(LOCKED_BORDER));
        }
    }
    if location == Location::Inventory {
        // Empty wells are decorative until the server supplies a real container capacity.
        // Never send a manual sort request for an unreported index.
        let visible = capacity.div_ceil(COLUMNS).max(BACKPACK_ROWS) * COLUMNS;
        for _ in capacity..visible {
            let well = commands
                .spawn((
                    Name::new("Backpack well"),
                    source::frame(skins.inset.clone(), [1.; 4]),
                    BackgroundColor(Color::srgb_u8(66, 66, 65)),
                    Node {
                        width: px(CELL),
                        height: px(CELL),
                        ..default()
                    },
                    Pickable::IGNORE,
                ))
                .id();
            commands.entity(grid).add_child(well);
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
            source::frame(skins.inset.clone(), [1.; 4]),
            BackgroundColor(Color::srgb_u8(66, 66, 65)),
            Node {
                width: px(CELL),
                height: px(CELL),
                border: UiRect::all(px(1.)),
                flex_shrink: 0.,
                ..default()
            },
            BorderColor::all(if selected { Color::WHITE } else { Color::NONE }),
        ))
        .observe(actions::select)
        .observe(actions::click)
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
                Node {
                    width: px(32.),
                    height: px(32.),
                    ..default()
                },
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

pub(super) fn container(
    commands: &mut Commands,
    skins: &Skins,
    parent: Entity,
    view: &oteryn_session::container_tree::ContainerView,
    snapshot: &Snapshot,
    scene: &crate::scene::Scene,
) {
    let page = snapshot.containers.page(view);
    let needs_refresh = snapshot.containers.page_needs_refresh(view.view_id);
    let title = if let Some(page) = view.browse {
        format!("Browse Field ({}/{})", view.entries.len(), page.total)
    } else {
        let name = snapshot
            .windows
            .get(&view.view_id)
            .and_then(|window| window.name.as_deref());
        let fallback = format!("Container #{}", view.view_id + 1);
        let name = name.unwrap_or(&fallback);
        if needs_refresh {
            name.to_owned()
        } else {
            let total = page.map_or(view.entries.len(), |page| usize::from(page.total));
            format!("{name} ({total}/{})", view.capacity)
        }
    };
    let panel = if snapshot.manual_sort && view.browse.is_none() {
        // Tibia Global renders container names orange while Manual Sort Mode is on.
        let [r, g, b] = oteryn_client_ui::container_manual_sort::ACTIVE_TITLE_RGB;
        titled_panel(commands, skins, parent, &title, Color::srgb_u8(r, g, b))
    } else {
        panel(commands, skins, parent, &title)
    };
    let row = commands
        .spawn(Node {
            column_gap: px(3.),
            ..default()
        })
        .id();
    commands.entity(panel).add_child(row);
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
            view: view.view_id,
            handle: view.container_handle,
        })
    } else if snapshot.browse && view.browse.is_none() && !carried {
        Some(Control::GroundUp {
            generation: snapshot.generation,
            view: view.view_id,
            handle: view.container_handle,
        })
    } else {
        None
    };
    // Up, Close, Sort and Move contents share the 162 px inside a docked container window.
    if let Some(up) = up {
        button(commands, skins, row, "Up", up, 16.);
    }
    button(
        commands,
        skins,
        row,
        "Close",
        Control::Close {
            generation: snapshot.generation,
            view: view.view_id,
            handle: view.container_handle,
        },
        30.,
    );
    if view.browse.is_none() {
        let sort = commands
            .spawn((
                source::button(skins.buttons.clone(), 24.),
                super::super::ContainerToolLaunch {
                    generation: snapshot.generation,
                    view: view.view_id,
                    handle: view.container_handle,
                },
            ))
            .observe(super::super::launch_container_tool)
            .id();
        if !snapshot.sort_available {
            commands
                .entity(sort)
                .try_insert(bevy::ui::InteractionDisabled);
        }
        let caption = commands
            .spawn(source::button_caption("Sort", skins.font.clone()))
            .id();
        commands.entity(sort).add_child(caption);
        commands.entity(row).add_child(sort);
    }
    super::super::bulk::header(commands, skins, row, snapshot.generation, view);
    if let Some(page) = page {
        page_controls(
            commands,
            skins,
            panel,
            snapshot.generation,
            view,
            page,
            needs_refresh,
        );
    }
    let body = presentation::body(
        commands,
        skins,
        panel,
        snapshot.generation,
        view,
        snapshot.windows.get(&view.view_id),
        snapshot.manual_sort,
    );
    commands.entity(body).try_insert(presentation::Body(
        view.view_id,
        view.container_handle,
        presentation::page_offset(&snapshot.containers, view),
    ));
    let mut entries = snapshot.containers.visible_rows(view).to_vec();
    if !snapshot.manual_sort
        && snapshot
            .windows
            .get(&view.view_id)
            .is_some_and(|window| window.containers_first)
    {
        entries.sort_by_key(|item| scene.container_flag(item.appearance_id) != Some(true));
    }
    let locked = snapshot.containers.insertion_locked(view.container_handle);
    grid(
        commands,
        skins,
        body,
        snapshot.generation,
        Location::Container {
            view: view.view_id,
            handle: view.container_handle,
        },
        &entries,
        usize::from(page.map_or(view.capacity, |page| page.page_size.min(view.capacity)))
            .max(entries.len()),
        (!needs_refresh && !locked).then_some(ItemMoveDestination::Container(
            view.container_handle,
            page.map(|page| u32::from(page.offset)),
        )),
        locked,
        snapshot.selection,
    );
}

pub(super) fn corpse(commands: &mut Commands, skins: &Skins, parent: Entity, snapshot: &Snapshot) {
    let Some(corpse) = snapshot.containers.corpse() else {
        return;
    };
    let Some(handle) = corpse.container_handle else {
        return;
    };
    let panel = panel(
        commands,
        skins,
        parent,
        &format!("Corpse ({})", corpse.entries.len()),
    );
    button(
        commands,
        skins,
        panel,
        "Close",
        Control::CloseCorpse {
            generation: snapshot.generation,
            handle,
        },
        42.,
    );
    grid(
        commands,
        skins,
        panel,
        snapshot.generation,
        Location::Corpse(handle),
        &corpse.entries,
        corpse.entries.len(),
        None,
        false,
        snapshot.selection,
    );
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
    parent: Entity,
    generation: u64,
    view: &oteryn_session::container_tree::ContainerView,
    page: oteryn_session::container_tree::ContainerPage,
    needs_refresh: bool,
) {
    let row = commands
        .spawn(Node {
            align_items: AlignItems::Center,
            column_gap: px(3.),
            ..default()
        })
        .id();
    commands.entity(parent).add_child(row);
    let width = u16::from(page.page_size);
    if !needs_refresh {
        let count = page.total.div_ceil(width).max(1);
        label(
            commands,
            skins,
            row,
            &format!("Page {}/{}", page.offset / width + 1, count),
        );
    }
    for (action, available, name, caption, button_width) in [
        (
            PageAction::Previous,
            !needs_refresh && page.offset > 0,
            "previous",
            "Prev",
            34.,
        ),
        (
            PageAction::Next,
            !needs_refresh && page.offset.saturating_add(width) < page.total,
            "next",
            "Next",
            34.,
        ),
        (PageAction::First, needs_refresh, "first", "First page", 68.),
    ] {
        if available {
            let entity = commands
                .spawn((
                    Name::new(format!("inventory.container.page.{name}")),
                    source::button(skins.buttons.clone(), button_width),
                    PageButton {
                        generation,
                        view: view.view_id,
                        handle: view.container_handle,
                        page,
                        action,
                    },
                ))
                .observe(activate_page)
                .id();
            let caption = commands
                .spawn(source::button_caption(caption, skins.font.clone()))
                .id();
            commands.entity(entity).add_child(caption);
            commands.entity(row).add_child(entity);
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

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
