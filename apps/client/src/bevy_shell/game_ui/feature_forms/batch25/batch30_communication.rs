//! The Ignore List window: what each of its buttons and check boxes changes, and nothing else.
use super::{button, fill, reads};
use crate::bevy_shell::{
    click_harness::{Client, SIZES, TestResult, options_page::named, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played},
    },
};
use bevy::prelude::App;
use oteryn_client_ui::chat::NameList;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatRoomSet},
};

const NO_NAME: &str = "Choose a valid player name; communication lists hold at most 200 names";

/// The check boxes from "Ignore Private Messages" to "Allow VIPs to message you", then the
/// ignored, allowed and blocked names.
#[derive(Debug, Default, PartialEq, Eq)]
struct Lists {
    marks: [bool; 5],
    ignored: Vec<String>,
    allowed: Vec<String>,
    blocked: Vec<String>,
}

fn names(list: &NameList) -> Vec<String> {
    list.iter().map(str::to_owned).collect()
}

fn lists(app: &App) -> Option<Lists> {
    let lists = Live::play(app)?.link.chat_panel().console.communication;
    Some(Lists {
        marks: [
            lists.block_private,
            lists.block_yells,
            !lists.ignore_suspended,
            !lists.whitelist_suspended,
            lists.allow_vips,
        ],
        ignored: names(&lists.ignored),
        allowed: names(&lists.whitelist),
        blocked: names(&lists.blacklist),
    })
}

/// Clicks the button of this number and waits for the lists it makes.
fn press(client: &mut Client, number: usize, wanted: &Lists) -> TestResult {
    client.option_press(&format!("button {number}"), |app| button(app, Some(number)))?;
    let mut last = None;
    client
        .wait("the changed lists", |app| {
            last = lists(app);
            last.as_ref() == Some(wanted)
        })
        .map_err(|error| format!("{error}: button {number}, {last:?} for {wanted:?}").into())
}

fn some(name: &str) -> Vec<String> {
    vec![name.to_owned()]
}

#[test]
fn every_button_of_the_ignore_list_changes_its_own_list_or_mark() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
            let mut played = Played::new(
                size,
                &[6, chat::CAPABILITY_CHAT_V1],
                &[DomainSnapshot {
                    domain_id: chat::STATE_DOMAIN_CHAT,
                    revision: 0,
                    snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
                    payload: &rooms,
                }],
                |_, _| Ok(Answer::reject(Vec::new())),
            )?;
            let client = &mut played.client;
            client.wait("the chat of the session", |app| {
                Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
            })?;
            client.click("the Ignore List button", |app| {
                named(app, "chat.ignore-list")
            })?;
            // Both lists are in use from the start; a mark shows for each.
            let mut now = Lists {
                marks: [false, false, true, true, false],
                ..Lists::default()
            };

            press(client, 0, &now)?;
            reads(client, NO_NAME)?;
            fill(client, 0, "Bryn")?;
            fill(client, 1, "Elane")?;
            now.ignored = some("Bryn");
            press(client, 0, &now)?;
            now.allowed = some("Elane");
            press(client, 1, &now)?;
            now.blocked = some("Bryn");
            press(client, 2, &now)?;
            reads(client, "Blacklist: Bryn")?;
            now.ignored.clear();
            press(client, 9, &now)?;
            now.allowed.clear();
            press(client, 10, &now)?;

            // One button takes the name off every list.
            now.ignored = some("Bryn");
            press(client, 0, &now)?;
            fill(client, 1, "Bryn")?;
            now.allowed = some("Bryn");
            press(client, 1, &now)?;
            now.ignored.clear();
            now.allowed.clear();
            now.blocked.clear();
            press(client, 3, &now)?;

            for (mark, number) in (4..=8).enumerate() {
                let old = now.marks[mark];
                now.marks[mark] = !old;
                press(client, number, &now)?;
                now.marks[mark] = old;
                press(client, number, &now)?;
            }
            // The lists are the player's own: the server hears nothing of them.
            assert!(played.unread(chat::COMMAND_TYPE_CHAT_INTENT).is_empty());
        }
        Ok(())
    })
}
