//! The windows of two open containers under a real pointer.
use super::*;
use crate::bevy_shell::click_harness::{Client, TestResult, scenario};
use crate::combat_input::PlayCommand;
use bevy::input::ButtonState;
use oteryn_client_runtime::container_tree::{ContainerView, ContainerViews};
use oteryn_session::{
    AppliedDelta, CharacterInventory, ItemEntry, SessionEvent, container_tree::ContainerViewIntent,
};

const BAG_A: u64 = 50;
const BAG_B: u64 = 51;

fn item(handle: u64) -> TestResult<ItemEntry> {
    Ok(ItemEntry {
        appearance_id: 0,
        handle: handle.try_into()?,
        item_definition_ref: 42.try_into()?,
        count: 1.try_into()?,
        sub_type: 0,
    })
}
fn bag(view_id: u8, handle: u64, content: u64) -> TestResult<ContainerView> {
    Ok(ContainerView {
        view_id,
        container_handle: handle.try_into()?,
        parent_handle: None,
        capacity: 20,
        entries: vec![item(content)?],
        browse: None,
    })
}
/// Two bags of five rows with one item each.
fn client(first: u64) -> TestResult<Client> {
    let mut client = Client::new([1920, 1080], move |owner, outbox| {
        owner
            .settings
            .preferences
            .visible_panels
            .retain(|panel| panel != "battle" && panel != "minimap");
        crate::play::PlayLink::bevy_items_fixture(
            outbox,
            Some(CharacterInventory {
                main_backpack: Some(item(60)?),
                entries: Vec::new(),
                equipment: Vec::new(),
            }),
            Some(ContainerViews {
                views: vec![bag(0, first, 7)?, bag(1, BAG_B, 8)?],
            }),
            false,
            true,
        );
        Ok(())
    })?;
    // Both windows take their first height and place.
    client.shown("bag A", |app| frame(app, 0))?;
    client.shown("bag B", |app| frame(app, 1))?;
    // The login opened the main backpack, which the tests are not about.
    let handle = 60.try_into()?;
    client.command("the main backpack", |command| {
        (command
            == PlayCommand::ContainerView(ContainerViewIntent::Open {
                handle,
                replace_view: None,
            }))
        .then_some(())
    })?;
    Ok(client)
}

fn find<T: Component>(app: &mut App, wanted: impl Fn(&T) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &T)>()
        .iter(world)
        .find_map(|(entity, part)| wanted(part).then_some(entity))
}
fn frame(app: &mut App, view: u8) -> Option<Entity> {
    find::<WidgetFrame>(app, |frame| frame.0 == Widget::Container(view))
}
fn title(app: &mut App, view: u8) -> Option<Entity> {
    find::<TitleBar>(app, |bar| bar.widget == Widget::Container(view))
}
fn edge(app: &mut App, view: u8) -> Option<Entity> {
    find::<Resize>(app, |edge| edge.widget == Widget::Container(view))
}
fn title_button(app: &mut App, wanted: TitleButton) -> Option<Entity> {
    find::<TitleButton>(app, |button| *button == wanted)
}
/// Right-clicks the title of bag A and chooses the line that locks or frees it.
fn choose_lock(client: &mut Client, lock: bool) -> TestResult {
    use crate::bevy_shell::ui::window_layout::menu::Entry;
    client.player_right_click("the title", |app| title(app, 0))?;
    client.click("the lock line", |app| {
        find::<Entry>(app, |entry| *entry == Entry::Lock(lock))
    })?;
    // The closed menu fences the windows until its frame ends.
    client.app.update();
    Ok(())
}
/// Whether the slots of a window show, and their height in rows of slots.
fn body(app: &mut App, view: u8) -> Option<(Display, f32)> {
    let world = app.world_mut();
    world
        .query::<(&Body, &Node)>()
        .iter(world)
        .find(|(body, _)| body.0 == Widget::Container(view))
        .map(|(_, node)| {
            let height = match node.height {
                Val::Px(height) => height,
                _ => f32::NAN,
            };
            (node.display, height / ROW)
        })
}
/// The column and the vertical place of a window.
fn spot(app: &mut App, view: u8) -> Option<(Entity, f32)> {
    let entity = frame(app, view)?;
    let world = app.world();
    Some((
        world.get::<ChildOf>(entity)?.parent(),
        world.get::<UiGlobalTransform>(entity)?.translation.y,
    ))
}
/// Drags the lower edge of a window as far as the pointer goes to this height.
fn pull(client: &mut Client, view: u8, y: f32) -> TestResult {
    let from = client.reach("the lower edge", |app| edge(app, view))?;
    client.button(ButtonState::Pressed)?;
    for step in 1..=4_u8 {
        client.move_to(
            from.lerp(Vec2::new(from.x, y), f32::from(step) / 4.)
                .round(),
        )?;
    }
    client.button(ButtonState::Released)
}
fn quiet(client: &mut Client) {
    while let Ok(command) = client.commands.try_recv() {
        assert!(
            !matches!(command, PlayCommand::ContainerView(_)),
            "a window change is not told to the server: {command:?}"
        );
    }
}

#[test]
fn container_windows_minimize_and_resize_independently_without_closing() -> TestResult {
    scenario(|| {
        let mut client = client(BAG_A)?;
        // One row holds an item, so one row shows first.
        assert_eq!(body(&mut client.app, 0), Some((Display::Flex, 1.)));
        assert_eq!(body(&mut client.app, 1), Some((Display::Flex, 1.)));
        pull(&mut client, 0, 1070.)?;
        client.wait("all rows of bag A", |app| {
            body(app, 0) == Some((Display::Flex, 5.))
        })?;
        assert_eq!(body(&mut client.app, 1), Some((Display::Flex, 1.)));
        let minimise = TitleButton::Minimise(Widget::Container(0));
        client.click("minimise", |app| title_button(app, minimise))?;
        client.wait("bag A minimised", |app| {
            body(app, 0).is_some_and(|(display, _)| display == Display::None)
        })?;
        assert_eq!(body(&mut client.app, 1), Some((Display::Flex, 1.)));
        client.click("restore", |app| title_button(app, minimise))?;
        client.wait("bag A as high as before", |app| {
            body(app, 0) == Some((Display::Flex, 5.))
        })?;
        quiet(&mut client);
        Ok(())
    })
}

#[test]
fn container_geometry_rejects_recycled_views_and_bounds_row_controls() -> TestResult {
    scenario(|| {
        let mut client = client(BAG_A)?;
        pull(&mut client, 0, 1070.)?;
        client.wait("no more than all rows", |app| {
            body(app, 0).is_some_and(|(_, rows)| rows == 5.)
        })?;
        // The window number shows another container, of only two rows.
        let mut smaller = bag(0, 99, 9)?;
        smaller.capacity = 8;
        client
            .outbox
            .push(vec![SessionEvent::ContainerViews(AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: ContainerViews {
                    views: vec![smaller, bag(1, BAG_B, 8)?],
                },
            })]);
        client.wait("no more than the two rows of the next container", |app| {
            body(app, 0).is_some_and(|(_, rows)| rows == 2.)
        })?;
        pull(&mut client, 0, 5.)?;
        client.wait("no less than one row", |app| {
            body(app, 0).is_some_and(|(_, rows)| rows == 1.)
        })?;
        quiet(&mut client);
        Ok(())
    })
}

#[test]
fn a_container_window_moves_below_another_and_keeps_its_place_when_saved() -> TestResult {
    scenario(|| {
        let mut client = client(BAG_A)?;
        // The window in the hand lies over the place where it is dropped.
        client.hold_drag(
            ("the title of bag A", |app| title(app, 0)),
            ("the lower edge of bag B", |app| edge(app, 1)),
        )?;
        client.drop_held()?;
        client.wait("bag A below bag B", |app| {
            matches!((spot(app, 0), spot(app, 1)), (Some(a), Some(b)) if a.0 == b.0 && a.1 > b.1)
        })?;
        pull(&mut client, 1, 1070.)?;
        let mut kept = client.app.world().resource::<SidebarWidgets>().clone();
        let path = std::env::temp_dir().join(format!(
            "oteryn-container-panes-{}.json",
            std::process::id()
        ));
        kept.save(&path)?;
        let loaded = SidebarWidgets::load(&path);
        std::fs::remove_file(&path)?;
        assert_eq!(loaded?, kept, "the next login finds the same windows");
        assert_eq!(
            kept.entry(Widget::Container(1))
                .and_then(|entry| entry.height),
            Some(5. * ROW)
        );
        quiet(&mut client);
        Ok(())
    })
}

#[test]
fn a_double_click_on_the_title_minimises_and_a_lock_holds_the_window() -> TestResult {
    scenario(|| {
        let mut client = client(BAG_A)?;
        let at = client.reach("the title", |app| title(app, 0))?;
        for state in [
            ButtonState::Pressed,
            ButtonState::Released,
            ButtonState::Pressed,
            ButtonState::Released,
        ] {
            client.move_to(at)?;
            client.button(state)?;
        }
        client.wait("bag A minimised", |app| {
            body(app, 0).is_some_and(|(display, _)| display == Display::None)
        })?;
        choose_lock(&mut client, true)?;
        let before = client
            .app
            .world()
            .resource::<SidebarWidgets>()
            .entry(Widget::Container(0))
            .copied();
        client.drag(
            ("the locked title", |app| title(app, 0)),
            ("the lower edge of bag B", |app| edge(app, 1)),
        )?;
        for _ in 0..3 {
            client.app.update();
        }
        let after = client
            .app
            .world()
            .resource::<SidebarWidgets>()
            .entry(Widget::Container(0))
            .copied();
        assert!(before.is_some_and(|entry| entry.locked));
        assert_eq!(after, before);
        choose_lock(&mut client, false)?;
        assert!(
            client
                .app
                .world()
                .resource::<SidebarWidgets>()
                .entry(Widget::Container(0))
                .is_some_and(|entry| !entry.locked)
        );
        Ok(())
    })
}

#[test]
fn the_close_button_closes_only_its_own_container() -> TestResult {
    scenario(|| {
        let mut client = client(BAG_A)?;
        client.click("close bag B", |app| {
            find::<Name>(app, |name| name.as_str() == "inventory.container.1.close")
        })?;
        let asked = client.command("container view", |command| match command {
            PlayCommand::ContainerView(intent) => Some(intent),
            _ => None,
        })?;
        assert_eq!(asked, ContainerViewIntent::Close { view_id: 1 });
        Ok(())
    })
}
