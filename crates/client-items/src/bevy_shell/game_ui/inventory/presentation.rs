//! Session-local container window state and authoritative browse-page navigation.
use super::*;
use crate::bevy_shell::ui::sheet;
use oteryn_client_ui_bevy as source;
use oteryn_session::{
    ItemHandle,
    browse_field::{BrowseFieldIntent, BrowseFieldPage, encode_browse_field_intent},
    container_tree::{ContainerView, ContainerViews},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    pub handle: ItemHandle,
    /// The rows that held an item when the container was opened: its window's first height.
    pub filled: u8,
    pub containers_first: bool,
    pub move_nested: bool,
    /// The container's own item, for the picture in the title.
    pub item: Option<ItemEntry>,
    pub name: Option<String>,
    name_requested: bool,
}
#[derive(Clone, Copy)]
struct Binding {
    view: u8,
    handle: ItemHandle,
}
#[derive(Component, Clone, Copy)]
struct Action {
    generation: u64,
    binding: Binding,
    page: BrowseFieldPage,
    index: u16,
}

impl Window {
    pub fn new(view: &ContainerView) -> Self {
        Self {
            handle: view.container_handle,
            filled: u8::try_from(view.entries.len().div_ceil(4))
                .unwrap_or(u8::MAX)
                .max(1),
            containers_first: false,
            // `containers.lua` starts without `moveNestedContainers`: whole bags stay.
            move_nested: false,
            item: None,
            name: None,
            name_requested: false,
        }
    }
}
/// `containers.lua` writes the name with a capital and cuts it after 14 letters.
pub fn title(view: &ContainerView, window: Option<&Window>) -> String {
    if view.browse.is_some() {
        return tr!("Browse Field").into();
    }
    let Some(name) = window.and_then(|window| window.name.as_deref()) else {
        return lfmt!("Container #{}", view.view_id + 1);
    };
    let mut letters = name.chars();
    let name: String = letters
        .next()
        .into_iter()
        .flat_map(char::to_uppercase)
        .chain(letters)
        .collect();
    if name.chars().count() > 14 {
        name.chars().take(14).chain("...".chars()).collect()
    } else {
        name
    }
}
/// The first item shown: another page is another list and starts at the top.
pub(super) fn page_offset(
    panel: &oteryn_client_ui::container_tree::ContainerPanel,
    view: &ContainerView,
) -> u16 {
    view.browse
        .map(|page| page.index)
        .or_else(|| panel.page(view).map(|page| page.offset))
        .unwrap_or(0)
}
pub(super) fn retain(ui: &mut InventoryUi, owner: &HostOwner, views: Option<&ContainerViews>) {
    ui.windows.retain(|id, window| {
        views.is_some_and(|views| {
            views
                .views
                .iter()
                .any(|view| view.view_id == *id && view.container_handle == window.handle)
        })
    });
    let (Some(views), Some(play)) = (views, &owner.play) else {
        return;
    };
    let inspection = play.link.inspection_panel();
    // Share the existing single-flight inspection owner only while both user presenters are idle.
    let mut request = inspection.selected
        && owner.phase == crate::bevy_shell::owner::Phase::Playing
        && !inspection.open
        && !inspection.catalogue_open
        && !inspection.pending
        && !owner.modal_active()
        && ui.menu.is_none()
        && ui.prompt.is_none()
        && !play.view.gameplay_input_blocked(&play.link);
    let manual_sort = play.link.container_manual_sort_active();
    for view in &views.views {
        let window = ui
            .windows
            .entry(view.view_id)
            .or_insert_with(|| Window::new(view));
        if manual_sort {
            window.containers_first = false;
        }
        if view.browse.is_some() {
            continue;
        }
        if !inspection.pending
            && inspection.last_request
                == Some(oteryn_client_ui::inspection::Request::Item(
                    view.container_handle,
                ))
            && let Some(reply) = &inspection.reply
            && reply.status == 1
            && reply.items.len() == 1
            && window.name.as_ref() != Some(&reply.items[0].name)
        {
            window
                .name
                .get_or_insert_default()
                .clone_from(&reply.items[0].name);
        }
        if request && window.name.is_none() && !window.name_requested {
            window.name_requested = play
                .link
                .inspect(oteryn_client_ui::inspection::Request::Item(
                    view.container_handle,
                ));
            request = !window.name_requested;
        }
    }
}
/// The page row of a browse field window.
pub(super) fn browse_pages(
    commands: &mut Commands,
    skins: &Skins,
    row: Entity,
    generation: u64,
    view: &ContainerView,
    page: BrowseFieldPage,
) {
    let capacity = u16::from(view.capacity.max(1));
    let [previous, next] = page_row(
        commands,
        skins,
        row,
        [
            page.index / capacity + 1,
            page.total.max(1).div_ceil(capacity),
        ],
    );
    for (holder, name, caption, index) in [
        (previous, "previous", "<", page.index.checked_sub(capacity)),
        (
            next,
            "next",
            ">",
            page.index
                .checked_add(capacity)
                .filter(|index| *index < page.total),
        ),
    ] {
        let Some(index) = index else { continue };
        let entity = commands
            .spawn((
                Name::new(format!("inventory.container.{}.{name}", view.view_id)),
                Action {
                    generation,
                    binding: Binding {
                        view: view.view_id,
                        handle: view.container_handle,
                    },
                    page,
                    index,
                },
                source::button(skins.buttons.clone(), 20.),
            ))
            .observe(activate)
            .with_child(source::button_caption(caption, skins.font.clone()))
            .id();
        commands.entity(holder).add_child(entity);
    }
}
/// `pagePanel` of `container.otui`: the page in the middle and a place for an arrow at each
/// end. The places keep their size, so the text stands still when an arrow goes away.
pub(super) fn page_row(
    commands: &mut Commands,
    skins: &Skins,
    row: Entity,
    [current, count]: [u16; 2],
) -> [Entity; 2] {
    let mut place = || {
        commands
            .spawn((
                sheet::styled(
                    "inventory.page_button",
                    Node {
                        flex_shrink: 0.,
                        ..default()
                    },
                ),
                Pickable::IGNORE,
            ))
            .id()
    };
    let (previous, next) = (place(), place());
    let middle = commands
        .spawn((
            sheet::styled(
                "inventory.page_caption",
                Node {
                    flex_grow: 1.,
                    justify_content: JustifyContent::Center,
                    ..default()
                },
            ),
            Pickable::IGNORE,
        ))
        .id();
    let text = lfmt!("Page {} of {}", current, count);
    super::view::label(commands, skins, middle, &text);
    commands.entity(row).add_children(&[previous, middle, next]);
    [previous, next]
}
fn activate(
    event: On<Activate>,
    guard: ModalGuard,
    controls: Query<&Action>,
    owner: NonSend<HostOwner>,
    ui: Res<InventoryUi>,
) {
    if !guard.allows(event.entity)
        || owner.phase != crate::bevy_shell::owner::Phase::Playing
        || owner.modal_active()
        || ui.prompt.is_some()
        || ui.menu.is_some()
        || ui.dragged.is_some()
    {
        return;
    }
    let Ok(action) = controls.get(event.entity) else {
        return;
    };
    if owner.generation() != action.generation {
        return;
    }
    let Some(play) = &owner.play else {
        return;
    };
    if play.view.gameplay_input_blocked(&play.link) {
        return;
    }
    let panel = play.link.container_panel();
    let Some(view) = panel.views.as_ref().and_then(|views| {
        views.views.iter().find(|view| {
            view.view_id == action.binding.view && view.container_handle == action.binding.handle
        })
    }) else {
        return;
    };
    if panel.pending
        || view.browse != Some(action.page)
        || !action.index.is_multiple_of(u16::from(view.capacity))
        || action.index >= action.page.total
    {
        return;
    }
    if let Ok(payload) = encode_browse_field_intent(&BrowseFieldIntent::Seek {
        view_id: action.binding.view,
        index: action.index,
    }) {
        play.link.browse_field_request(payload);
    }
}
