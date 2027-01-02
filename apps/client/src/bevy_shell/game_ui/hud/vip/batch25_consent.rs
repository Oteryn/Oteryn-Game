//! Who may see the player's logins: a request is answered and a grant taken back in the VIP list.
use super::{
    batch13_edit_wire::{ALICE, answer, expect, frames, list, plain, request, reveal, vip_list},
    batch18_sort_and_hide::{list_menu, open_list_menu},
    consent::Action as Answer,
    *,
};
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, options_page::named, scenario};
use oteryn_session::test_support::wire::vip;

const BOB: u64 = 7;
const CAROL: u64 = 8;

/// The list with Alice and these consents, as `game_vip_execute` (migration 0163) projects it.
fn view(consents: &[(u64, &str, bool)]) -> String {
    let rows: Vec<String> = consents
        .iter()
        .map(|(handle, name, accepted)| {
            format!(
                r#"{{"accepted":{accepted},"expires":1800000000,"handle":{handle},"name":"{name}"}}"#
            )
        })
        .collect();
    let consents = format!(r#""consents":[{}]"#, rows.join(","));
    list(&[&plain(ALICE, "Alice")]).replace(r#""consents":[]"#, &consents)
}

/// The label that reads exactly this.
fn caption(app: &mut App, wanted: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Text)>()
        .iter(world)
        .find_map(|(entity, text)| (text.0 == wanted).then_some(entity))
}

fn reads(client: &mut Client, wanted: &str) -> TestResult {
    client.wait(wanted, |app| caption(app, wanted).is_some())
}

/// Clicks the consent button that `wanted` names.
fn press(client: &mut Client, what: &str, wanted: impl Fn(Answer) -> bool) -> TestResult {
    let button = |app: &mut App| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Control)>()
            .iter(world)
            .find_map(|(entity, control)| match control.command {
                Action::Consent(answer) if wanted(answer) => Some(entity),
                _ => None,
            })
    };
    reveal(client, "the list", |app| {
        let world = app.world_mut();
        world
            .query_filtered::<Entity, With<List>>()
            .iter(world)
            .next()
    })?;
    client.click_scrolled(what, button)
}

fn numbered(operation: vip::Operation, number: u64) -> vip::Request {
    vip::Request {
        number,
        ..request(operation)
    }
}

/// The server's answers and the player's grants name the player whose button was clicked.
#[test]
fn a_request_is_accepted_and_the_grant_revoked_for_that_player() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = vip_list(size, &view(&[]))?;
            list_menu(&mut live, "vip.refresh")?;
            expect(&mut live.server, 2, &request(vip::Operation::Query))?;
            let asked = view(&[(BOB, "Bob", true), (CAROL, "Carol", false)]);
            answer(&mut live.server, 2, 2, &asked)?;
            reads(&mut live.client, "Access granted — Bob")?;
            reads(&mut live.client, "Incoming request — Carol")?;

            press(&mut live.client, "Accept", |action| {
                matches!(action, Answer::Accept(CAROL))
            })?;
            expect(
                &mut live.server,
                3,
                &numbered(vip::Operation::Accept, CAROL),
            )?;
            frames(&mut live.client);
            reads(&mut live.client, "Incoming request — Carol")?;
            answer(&mut live.server, 3, 3, "")?;
            expect(&mut live.server, 4, &request(vip::Operation::Query))?;
            let granted = view(&[(BOB, "Bob", true), (CAROL, "Carol", true)]);
            answer(&mut live.server, 4, 3, &granted)?;
            reads(&mut live.client, "Access granted — Carol")?;

            press(&mut live.client, "Revoke", |action| {
                matches!(action, Answer::Revoke(CAROL))
            })?;
            expect(
                &mut live.server,
                5,
                &numbered(vip::Operation::Revoke, CAROL),
            )?;
            answer(&mut live.server, 5, 4, "")?;
            expect(&mut live.server, 6, &request(vip::Operation::Query))?;
            answer(&mut live.server, 6, 4, &view(&[(BOB, "Bob", true)]))?;
            live.client.wait("the grant of Carol gone", |app| {
                caption(app, "Access granted — Carol").is_none()
                    && caption(app, "Access granted — Bob").is_some()
            })?;
        }
        Ok(())
    })
}

/// Result 7 of `game_vip_execute`: the request expired while the player looked at it.
#[test]
fn a_rejected_request_leaves_and_an_expired_one_is_named() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let asked = view(&[(BOB, "Bob", false), (CAROL, "Carol", false)]);
            let mut live = vip_list(size, &asked)?;
            press(&mut live.client, "Reject", |action| {
                matches!(action, Answer::Reject(BOB))
            })?;
            expect(&mut live.server, 2, &numbered(vip::Operation::Reject, BOB))?;
            answer(&mut live.server, 2, 2, "")?;
            expect(&mut live.server, 3, &request(vip::Operation::Query))?;
            answer(&mut live.server, 3, 2, &view(&[(CAROL, "Carol", false)]))?;
            live.client.wait("the request of Bob gone", |app| {
                caption(app, "Incoming request — Bob").is_none()
                    && caption(app, "Incoming request — Carol").is_some()
            })?;

            press(&mut live.client, "Accept", |action| {
                matches!(action, Answer::Accept(CAROL))
            })?;
            expect(
                &mut live.server,
                4,
                &numbered(vip::Operation::Accept, CAROL),
            )?;
            let expired =
                vip::encode_result(7, 3, 0, 0, "").map_err(|error| format!("{error:?}"))?;
            live.server.accept(4, &expired)?;
            reads(&mut live.client, "This player is not in your list.")?;
            assert!(
                caption(&mut live.client.app, "Access granted — Carol").is_none(),
                "a refused answer grants nothing"
            );
        }
        Ok(())
    })
}

/// The next command after the closed list is the read of the list opened again.
#[test]
fn a_closed_list_answers_no_request() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = vip_list(size, &view(&[]))?;
            list_menu(&mut live, "vip.refresh")?;
            expect(&mut live.server, 2, &request(vip::Operation::Query))?;
            frames(&mut live.client);
            // The menu is open when the request arrives.
            open_list_menu(&mut live)?;
            answer(&mut live.server, 2, 2, &view(&[(CAROL, "Carol", false)]))?;
            let client = &mut live.client;
            reads(client, "Incoming request — Carol")?;
            client.key(
                KeyCode::Escape,
                bevy::input::keyboard::Key::Escape,
                bevy::input::ButtonState::Pressed,
            )?;
            client.key(
                KeyCode::Escape,
                bevy::input::keyboard::Key::Escape,
                bevy::input::ButtonState::Released,
            )?;
            client.wait("the menu closed", |app| {
                named(app, "vip.list_menu").is_none()
            })?;
            crate::bevy_shell::ui::toolbar::open_toolbar(
                &mut client.app.world_mut().non_send_mut::<HostOwner>(),
                crate::bevy_shell::ui::Control::Panel("vip"),
            );
            client.wait("the VIP list closed", |app| {
                !app.world()
                    .non_send::<HostOwner>()
                    .settings
                    .preferences
                    .panel_visible("vip")
            })?;
            frames(client);
            client.link()?.vip_open();
            expect(&mut live.server, 3, &request(vip::Operation::Query))?;
        }
        Ok(())
    })
}
