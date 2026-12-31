//! The VIP list changed with the mouse and the keyboard: each change goes to the server first
//! and shows after the server's new list.
use super::*;
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
    game_ui::{
        GameRegions,
        live_client_tests::{Live, Server},
    },
};
use bevy::ui::{CalculatedClip, UiGlobalTransform};
use oteryn_session::test_support::wire::{DomainSnapshot, chat, vip, vip_presence};
use std::time::{Duration, Instant};

pub(super) const ALICE: u64 = 1;
pub(super) const BOB: u64 = 2;

pub(super) fn list(entries: &[&str]) -> String {
    format!(
        r#"{{"consent_revision":0,"consents":[],"entries":[{}],"groups":[{{"group":1,"name":"Friends"}}],"next_entry":0,"shown":null}}"#,
        entries.join(",")
    )
}

/// A contact as the server lists it before any change.
pub(super) fn plain(entry: u64, name: &str) -> String {
    format!(
        r#"{{"confirmed":true,"description":"","entry":{entry},"groups":[],"icon":0,"name":"{name}","notify":true}}"#
    )
}

pub(super) fn request(operation: vip::Operation) -> vip::Request {
    vip::Request {
        operation,
        number: 0,
        text: String::new(),
        icon: 0,
        notify: false,
        groups: Vec::new(),
    }
}

/// The client's next command is exactly this request.
pub(super) fn expect(server: &mut Server, id: u64, request: &vip::Request) -> TestResult {
    let (kind, payload) = vip::encode_request(request).map_err(|error| format!("{error:?}"))?;
    server.command(id, kind, &payload)
}

/// The server accepts the command and answers with this revision and list.
pub(super) fn answer(server: &mut Server, id: u64, revision: u64, view: &str) -> TestResult {
    let payload =
        vip::encode_result(1, revision, 0, 0, view).map_err(|error| format!("{error:?}"))?;
    server.accept(id, &payload)
}

/// The client in the game with the VIP list open.
pub(super) fn vip_list(size: [u32; 2], view: &str) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(chat::ChatRoomSet::default());
    let (play, server) = Server::admit(
        &[
            6,
            chat::CAPABILITY_CHAT_V1,
            vip::CAPABILITY_VIP_V1,
            vip_presence::CAPABILITY_VIP_PRESENCE_V1,
        ],
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        }],
    )?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while !play.link.vip_panel().selected {
        assert!(Instant::now() < deadline, "the session has no VIP list");
        std::thread::yield_now();
    }
    let client = Client::new(size, |owner, _| {
        let mut preferences = owner.settings.preferences.clone();
        // The VIP list alone leaves the column room for all of it.
        preferences
            .visible_panels
            .retain(|panel| panel != "battle" && panel != "skills");
        preferences.visible_panels.push("vip".into());
        owner.settings.apply(preferences);
        owner.play = Some(play);
        Ok(())
    })?;
    let mut live = Live { client, server };
    expect(&mut live.server, 1, &request(vip::Operation::Query))?;
    answer(&mut live.server, 1, 1, view)?;
    live.client
        .wait("the row of Alice", |app| row(app, ALICE).is_some())?;
    Ok(live)
}

fn row(app: &mut App, entry: u64) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Row)>()
        .iter(world)
        .find_map(|(entity, row)| (row.entry == entry).then_some(entity))
}

/// The names in the list, in the order of their entries.
fn names(app: &mut App) -> Vec<String> {
    let world = app.world_mut();
    let mut rows: Vec<(u64, String)> = world
        .query::<(&VipNameLabel, &Text)>()
        .iter(world)
        .map(|(label, text)| (label.entry, text.0.clone()))
        .collect();
    rows.sort();
    rows.into_iter().map(|(_, name)| name).collect()
}

/// The part of the icon strip that Alice's row draws.
fn icon(app: &mut App) -> Option<Rect> {
    let world = app.world_mut();
    world
        .query::<(&presentation::Icon, &ImageNode)>()
        .iter(world)
        .find(|(icon, _)| icon.0 == ALICE)
        .and_then(|(_, image)| image.rect)
}

/// The arrow of the VIP widget's own scrollbar.
fn arrow(app: &App, name: &str) -> Option<Entity> {
    let world = app.world();
    let mut current = world.resource::<GameRegions>().vip;
    loop {
        current = world.get::<ChildOf>(current)?.parent();
        let found = world.get::<Children>(current).and_then(|parts| {
            parts.iter().find(|part| {
                world
                    .get::<Name>(*part)
                    .is_some_and(|found| found.as_str() == name)
            })
        });
        if found.is_some() {
            return found;
        }
    }
}

/// Clicks the arrows of the widget until the middle of the control shows in it.
pub(super) fn reveal(
    client: &mut Client,
    what: &str,
    find: impl Fn(&mut App) -> Option<Entity>,
) -> TestResult {
    client.scroll_sidebar_to("the arrow of the VIP widget", |app| {
        arrow(app, "Scroll down")
    })?;
    client.wait(what, |app| find(app).is_some())?;
    for _ in 0..60 {
        for _ in 0..3 {
            client.app.update();
        }
        let control = find(&mut client.app).ok_or_else(|| format!("{what} vanished"))?;
        let world = client.app.world();
        let at = world
            .get::<UiGlobalTransform>(control)
            .ok_or("no place")?
            .translation;
        let clip = world
            .get::<CalculatedClip>(control)
            .ok_or("the widget does not clip its rows")?;
        if clip.contains_point(at) {
            return Ok(());
        }
        let bottom = arrow(&client.app, "Scroll down").ok_or("no arrow")?;
        let bottom = client
            .app
            .world()
            .get::<UiGlobalTransform>(bottom)
            .ok_or("no place")?
            .translation;
        // A widget row above the lower arrow and still hidden is above the widget.
        let name = if at.y > bottom.y - 20. {
            "Scroll down"
        } else {
            "Scroll up"
        };
        client.click(name, |app| arrow(app, name))?;
    }
    Err(format!("{what} does not scroll into the VIP widget").into())
}

/// Opens the menu of the contact and clicks the entry that `wanted` names.
fn choose(
    client: &mut Client,
    entry: u64,
    what: &str,
    wanted: impl Fn(Action) -> bool,
) -> TestResult {
    let item = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Name, &Control)>()
            .iter(world)
            .find_map(|(entity, name, control)| {
                (name.as_str() == "vip.menu.action" && wanted(control.command)).then_some(entity)
            })
    };
    reveal(client, "the contact", |app| row(app, entry))?;
    client.player_right_click("the contact", |app| row(app, entry))?;
    client.click(what, item)
}

/// Some frames in which a change that did not wait for the server would show.
pub(super) fn frames(client: &mut Client) {
    for _ in 0..5 {
        client.app.update();
    }
}

/// OTClient's `onAddVip`: the list's menu asks for a name and sends it.
#[test]
fn a_vip_added_by_menu_and_dialog_shows_after_the_reply() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let alice = plain(ALICE, "Alice");
            let mut live = vip_list(size, &list(&[&alice]))?;
            let free = |app: &mut App| {
                let world = app.world_mut();
                world
                    .query_filtered::<Entity, With<List>>()
                    .iter(world)
                    .next()
            };
            reveal(&mut live.client, "the list", free)?;
            live.client.player_right_click("the list", free)?;
            live.client
                .click("Add new VIP", |app| named(app, "vip.add"))?;
            live.client
                .option_type("the name", |app| named(app, "vip.text"), "Charlie")?;
            live.client.click("OK", |app| named(app, "vip.save"))?;

            let add = vip::Request {
                text: "Charlie".into(),
                ..request(vip::Operation::Add)
            };
            expect(&mut live.server, 2, &add)?;
            frames(&mut live.client);
            assert_eq!(names(&mut live.client.app), ["Alice"]);

            answer(&mut live.server, 2, 2, "")?;
            expect(&mut live.server, 3, &request(vip::Operation::Query))?;
            let charlie = plain(BOB, "Charlie");
            answer(&mut live.server, 3, 2, &list(&[&alice, &charlie]))?;
            live.client.wait("the row of Charlie", |app| {
                names(app) == ["Alice", "Charlie"]
            })?;
        }
        Ok(())
    })
}

/// OTClient's `editVip`: description, icon, login notice and groups go out in one request, and
/// the row draws icon 2 of the strip, `setImageClip(24, 0, 12, 12)`.
#[test]
fn the_edit_dialog_sends_description_icon_notice_and_group() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let bob = plain(BOB, "Bob");
            let mut live = vip_list(size, &list(&[&plain(ALICE, "Alice"), &bob]))?;
            let before = Rect::new(0., 0., 12., 12.);
            live.client
                .wait("no icon yet", |app| icon(app) == Some(before))?;
            choose(&mut live.client, ALICE, "Edit", |action| {
                matches!(action, Action::Edit(ALICE))
            })?;
            live.client
                .option_type("the description", |app| named(app, "vip.text"), "Healer")?;
            for control in ["vip.icon.next", "vip.icon.next", "vip.notify"] {
                live.client.option_click(control)?;
            }
            live.client.option_press("the first group", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Control)>()
                    .iter(world)
                    .find_map(|(entity, control)| {
                        matches!(control.command, Action::Group(_, 1)).then_some(entity)
                    })
            })?;
            live.client.option_click("vip.save")?;

            let edit = vip::Request {
                number: ALICE,
                text: "Healer".into(),
                icon: 2,
                notify: false,
                groups: vec![1],
                ..request(vip::Operation::Edit)
            };
            expect(&mut live.server, 2, &edit)?;
            frames(&mut live.client);
            assert_eq!(icon(&mut live.client.app), Some(before));

            answer(&mut live.server, 2, 2, "")?;
            expect(&mut live.server, 3, &request(vip::Operation::Query))?;
            let healer = r#"{"confirmed":true,"description":"Healer","entry":1,"groups":[1],"icon":2,"name":"Alice","notify":false}"#;
            answer(&mut live.server, 3, 2, &list(&[healer, &bob]))?;
            live.client.wait("the second icon", |app| {
                icon(app) == Some(Rect::new(24., 0., 36., 12.))
            })?;
        }
        Ok(())
    })
}

/// OTClient's `removeVip`: the chosen contact leaves the list, the other one stays.
#[test]
fn a_vip_removed_by_its_menu_leaves_after_the_reply() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let alice = plain(ALICE, "Alice");
            let mut live = vip_list(size, &list(&[&alice, &plain(BOB, "Bob")]))?;
            choose(&mut live.client, BOB, "Remove", |action| {
                matches!(action, Action::Remove(BOB))
            })?;
            let remove = vip::Request {
                number: BOB,
                ..request(vip::Operation::Remove)
            };
            expect(&mut live.server, 2, &remove)?;
            frames(&mut live.client);
            assert_eq!(names(&mut live.client.app), ["Alice", "Bob"]);

            answer(&mut live.server, 2, 2, "")?;
            expect(&mut live.server, 3, &request(vip::Operation::Query))?;
            answer(&mut live.server, 3, 2, &list(&[&alice]))?;
            live.client
                .wait("Alice alone", |app| names(app) == ["Alice"])?;
        }
        Ok(())
    })
}

#[test]
fn enter_on_a_focused_contact_opens_its_dialog_and_leaves_the_chat_off() -> TestResult {
    scenario(|| {
        let mut live = vip_list(SIZES[0], &list(&[&plain(ALICE, "Alice")]))?;
        live.client
            .enter_on("the row of Alice", |app| row(app, ALICE))?;
        live.client.wait("the dialog of Alice", |app| {
            app.world()
                .resource::<State>()
                .draft
                .as_ref()
                .and_then(|draft| draft.contact.as_ref())
                .is_some_and(|contact| contact.entry == ALICE)
        })
    })
}
