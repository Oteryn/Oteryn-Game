//! The menu of a container's Sort button, by the pointer in the whole client.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, player_keys::button_captioned, scenario},
        controls::ContainerTool,
    },
    combat_input::PlayCommand,
};
use oteryn_client_runtime::{
    container_sort::{Request, SortKey},
    container_tree::{ContainerView, ContainerViews},
};

/// A client with one open bag; `warn` asks before a sort of nested containers.
fn client(size: [u32; 2], warn: bool) -> TestResult<Client> {
    Client::new(size, |owner, outbox| {
        let preferences = &mut owner.settings.preferences;
        preferences.visible_panels.retain(|panel| panel != "battle");
        preferences.gameplay.sort_recursive = false;
        preferences.gameplay.warn_recursive_sort = warn;
        one_bag(outbox)
    })
}

/// A session with one open bag that can be sorted.
fn one_bag(outbox: &crate::play::Outbox) -> TestResult {
    PlayLink::bevy_items_fixture(
        outbox,
        Some(CharacterInventory {
            main_backpack: None,
            entries: Vec::new(),
            equipment: Vec::new(),
        }),
        Some(ContainerViews {
            views: vec![ContainerView {
                view_id: 3,
                container_handle: 50.try_into()?,
                parent_handle: None,
                capacity: 8,
                entries: vec![entry(11, 7)?, entry(12, 3)?],
                browse: None,
            }],
        }),
        false,
        true,
    );
    outbox.bevy_sort_fixture();
    PlayLink::bevy_manual_sort_fixture(outbox, true);
    Ok(())
}

/// The character `id` enters with a session of its own.
fn login(client: &mut Client, id: u8) -> TestResult {
    let (link, commands, outbox) = play_channel();
    link.use_shared_frontend();
    one_bag(&outbox)?;
    let mut view = crate::play::PlayView::new(oteryn_renderer::TileCoord::new(100, 100), 7, &[])?;
    view.use_shared_frontend();
    let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
    let phase = owner.phase;
    owner.enter_character(Some([id; 16]));
    owner.play = Some(crate::bevy_shell::owner::ActivePlay { view, link });
    owner.phase = phase;
    (client.commands, client.outbox) = (commands, outbox);
    client.app.update();
    Ok(())
}

fn open(client: &mut Client) -> TestResult {
    let find = |app: &mut App| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<sort_menu::Launch>>()
            .iter(world)
            .next()
    };
    client.scroll_sidebar_to("Sort", find)?;
    client.click("Sort", find)
}

fn sorted(client: &mut Client) -> TestResult<Request> {
    client.command("sort", |command| match command {
        PlayCommand::Feature(command) => Request::decode(&command.payload),
        _ => None,
    })
}

const ORDERS: [&str; 8] = [
    "Sort Ascending by Name",
    "Sort Descending by Name",
    "Sort Ascending by Weight",
    "Sort Descending by Weight",
    "Sort Ascending by Expiry",
    "Sort Descending by Expiry",
    "Sort Ascending by Stack Size",
    "Sort Descending by Stack Size",
];

#[test]
fn the_sort_button_opens_a_menu_whose_order_sorts_that_container() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = client(size, false)?;
            open(&mut client)?;
            let rows = client.menu_rows();
            assert_eq!(rows.get(..8), Some(ORDERS.map(String::from).as_slice()));
            assert_eq!(
                rows.get(8..),
                Some(
                    [
                        "-",
                        "Sort Containers First",
                        "Sort Nested Containers",
                        "Use Manual Sort Mode",
                        "-",
                        "Move Contents to 'Obtain' Containers",
                        "Move Nested Containers",
                    ]
                    .map(String::from)
                    .as_slice()
                )
            );
            client.drain();
            client.choose("Sort Descending by Weight")?;
            assert_eq!(
                sorted(&mut client)?,
                Request {
                    view: 3,
                    key: SortKey::Weight,
                    descending: true,
                    recursive: false,
                    containers_first: false,
                }
            );
            assert!(client.menu_rows().is_empty());

            // The menu opened again marks the order the bag has.
            client.outbox.bevy_sort_answer(vec![1]);
            client.app.update();
            open(&mut client)?;
            let rows = client.menu_rows();
            let marked: Vec<_> = rows
                .iter()
                .take(8)
                .filter(|row| row.contains("[x]"))
                .collect();
            assert_eq!(marked, ["Sort Descending by Weight [x]"]);
        }
        Ok(())
    })
}

#[test]
fn a_sort_keeps_the_bags_first_when_the_menu_says_so() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], false)?;
        open(&mut client)?;
        client.choose("Sort Containers First")?;
        open(&mut client)?;
        client.drain();
        client.choose("Sort Ascending by Name")?;
        let request = sorted(&mut client)?;
        assert!(request.containers_first && !request.recursive);
        Ok(())
    })
}

#[test]
fn a_sort_of_nested_containers_is_asked_about_and_closes_its_question() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], true)?;
        open(&mut client)?;
        client.choose("Sort Nested Containers")?;
        open(&mut client)?;
        assert!(
            client
                .menu_rows()
                .contains(&"Sort Nested Containers [x]".to_owned())
        );
        client.drain();
        client.choose("Sort Ascending by Name")?;
        client.wait("the question", |app| {
            button_captioned(app, "Confirm recursive sort").is_some()
        })?;
        client.click("confirm", |app| {
            button_captioned(app, "Confirm recursive sort")
        })?;
        let request = sorted(&mut client)?;
        assert!(request.recursive && !request.descending);
        client.wait("no sort window", |app| {
            let world = app.world_mut();
            !world
                .query::<&Name>()
                .iter(world)
                .any(|name| name.as_str() == "Container Sort")
        })
    })
}

#[test]
fn manual_sort_mode_disables_the_orders_of_the_menu() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], false)?;
        open(&mut client)?;
        client.choose("Use Manual Sort Mode")?;
        assert!(client.link()?.container_manual_sort_active());
        open(&mut client)?;
        let rows = client.menu_rows();
        assert!(rows.iter().take(8).all(|row| row.ends_with(" (off)")));
        assert!(rows.contains(&"Sort Nested Containers (off)".to_owned()));
        assert!(rows.contains(&"Use Manual Sort Mode [x]".to_owned()));
        Ok(())
    })
}

#[test]
fn the_nested_choice_stays_when_another_choice_rebuilds_the_window() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], false)?;
        open(&mut client)?;
        client.choose("Sort Nested Containers")?;
        open(&mut client)?;
        client.choose("Sort Containers First")?;
        open(&mut client)?;
        let rows = client.menu_rows();
        for row in ["Sort Containers First [x]", "Sort Nested Containers [x]"] {
            assert!(rows.contains(&row.to_owned()), "{row}: {rows:?}");
        }
        client.drain();
        client.choose("Sort Ascending by Name")?;
        assert!(sorted(&mut client)?.recursive);
        Ok(())
    })
}

#[test]
fn a_refused_sort_is_told_on_the_screen_and_a_waiting_one_offers_no_second() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], false)?;
        open(&mut client)?;
        client.drain();
        client.choose("Sort Ascending by Name")?;
        sorted(&mut client)?;

        open(&mut client)?;
        let rows = client.menu_rows();
        assert!(rows.iter().take(8).all(|row| row.ends_with(" (off)")));
        assert!(rows.contains(&"Sort Nested Containers (off)".to_owned()));

        client.outbox.bevy_sort_answer(vec![2]);
        client.wait("the refusal", |app| {
            let world = app.world_mut();
            world
                .query::<&Text>()
                .iter(world)
                .any(|text| text.0 == "The server refused the container sort")
        })
    })
}

#[test]
fn a_menu_opened_first_in_manual_sort_mode_leaves_the_nested_choice_off() -> TestResult {
    scenario(|| {
        let mut client = client(SIZES[1], false)?;
        client
            .app
            .world_mut()
            .non_send_mut::<HostOwner>()
            .settings
            .preferences
            .gameplay
            .sort_recursive = true;
        assert!(client.link()?.toggle_container_manual_sort());
        open(&mut client)?;
        client.choose("Use Manual Sort Mode")?;
        assert!(!client.link()?.container_manual_sort_active());
        open(&mut client)?;
        client.drain();
        client.choose("Sort Ascending by Name")?;
        assert!(!sorted(&mut client)?.recursive);
        Ok(())
    })
}

#[test]
fn the_choices_of_the_menu_come_back_at_the_next_login_of_the_character() -> TestResult {
    const CHOSEN: [&str; 4] = [
        "Sort Ascending by Weight [x]",
        "Sort Containers First [x]",
        "Sort Nested Containers [x]",
        "Move Nested Containers [x]",
    ];
    let marked = |client: &mut Client| -> TestResult<Vec<String>> {
        open(client)?;
        let mut rows = client.menu_rows();
        rows.retain(|row| row.contains("[x]"));
        Ok(rows)
    };
    scenario(move || {
        let mut client = client(SIZES[1], false)?;
        login(&mut client, 3)?;
        for row in ["Move Nested Containers", "Sort Containers First"] {
            open(&mut client)?;
            client.choose(row)?;
        }
        open(&mut client)?;
        client.choose("Sort Nested Containers")?;
        open(&mut client)?;
        client.choose("Sort Ascending by Weight")?;

        login(&mut client, 4)?;
        assert!(marked(&mut client)?.is_empty(), "another character");
        client.choose("Move Nested Containers")?;

        login(&mut client, 3)?;
        assert_eq!(marked(&mut client)?, CHOSEN);
        // The manual mode comes back too, and the marks of the orders go with it.
        client.choose("Use Manual Sort Mode")?;
        login(&mut client, 3)?;
        assert!(client.link()?.container_manual_sort_active());
        let manual = ["Use Manual Sort Mode [x]", "Move Nested Containers [x]"];
        assert_eq!(marked(&mut client)?, manual);
        Ok(())
    })
}

/// The sort window and the container's menu show one check, and the character keeps it.
#[test]
fn the_nested_check_of_the_sort_window_comes_back_at_the_next_login() -> TestResult {
    const NESTED: &str = "Sort Nested Containers";
    let window = |client: &mut Client| -> TestResult {
        let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
        assert!(owner.request_container_tool(ContainerTool::Sort, None, None));
        client.wait("the sort window", |app| {
            button_captioned(app, NESTED).is_some()
        })
    };
    let checked = |client: &Client| -> TestResult<bool> {
        Ok(client.link()?.container_sort_panel().fields[3] == "1")
    };
    scenario(move || {
        let mut client = client(SIZES[1], false)?;
        login(&mut client, 3)?;
        window(&mut client)?;
        assert!(!checked(&client)?);
        client.click("the nested check", |app| button_captioned(app, NESTED))?;
        assert!(checked(&client)?);

        login(&mut client, 4)?;
        window(&mut client)?;
        assert!(!checked(&client)?, "another character");

        login(&mut client, 3)?;
        window(&mut client)?;
        assert!(checked(&client)?, "the window lost the choice");

        login(&mut client, 3)?;
        open(&mut client)?;
        let marked = format!("{NESTED} [x]");
        assert!(client.menu_rows().contains(&marked), "the menu differs");
        Ok(())
    })
}

#[test]
fn the_option_opens_a_container_with_all_its_rows() -> TestResult {
    use crate::bevy_shell::game_ui::hud_panes::containers::{ContainerPanes, ROW};
    scenario(|| {
        let mut client = client(SIZES[1], false)?;
        let height = |client: &Client| {
            let panes = client.app.world().resource::<ContainerPanes>();
            panes.height(3, None)
        };
        client.app.update();
        assert_eq!(height(&client), ROW, "two items fill one of two rows");
        let mut owner = client.app.world_mut().non_send_mut::<HostOwner>();
        let gameplay = &mut owner.settings.preferences.gameplay;
        gameplay.open_containers_maximised = true;
        client.app.update();
        assert_eq!(height(&client), ROW, "an open container keeps its height");
        login(&mut client, 3)?;
        assert_eq!(height(&client), 2. * ROW);
        Ok(())
    })
}
