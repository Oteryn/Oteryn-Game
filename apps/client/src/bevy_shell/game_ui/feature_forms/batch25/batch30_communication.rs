//! The Ignore List window: what each of its buttons and check boxes changes, and nothing else.
use super::{super::communication::CommunicationPart, button, fill, reads};
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, one_to_one, options_page::named, scenario},
        game_ui::live_client_tests::{
            Live, Server,
            batch17_script::{Answer, Played},
        },
        owner::HostOwner,
    },
    play::SettingsState,
};
use bevy::prelude::{App, Text, Vec2};
use oteryn_client_ui::chat::NameList;
use oteryn_session::test_support::wire::{
    DomainSnapshot,
    chat::{self, ChatRoomSet},
};
use std::path::Path;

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

/// A client with this settings file and the Ignore List open. The settings hold the lists of
/// the file before the window opens.
fn started(size: [u32; 2], path: &Path) -> TestResult<Live> {
    let rooms = chat::encode_chat_rooms(ChatRoomSet::default());
    let (play, server) = Server::admit(
        &[6, chat::CAPABILITY_CHAT_V1],
        &[DomainSnapshot {
            domain_id: chat::STATE_DOMAIN_CHAT,
            revision: 0,
            snapshot_type: chat::SNAPSHOT_TYPE_CHAT_V1,
            payload: &rooms,
        }],
    )?;
    let mut client = Client::new(size, |owner, _| {
        owner.settings = SettingsState::new(Some(path.into()));
        owner.play = Some(play);
        one_to_one(owner, size);
        Ok(())
    })?;
    client.wait("the chat of the session", |app| {
        Live::play(app).is_some_and(|play| play.link.chat_panel().selected)
    })?;
    client.click("the Ignore List button", |app| {
        named(app, "chat.ignore-list")
    })?;
    Ok(Live { client, server })
}

/// The names under "Ignored Players", those under "Allowed Players" and the line below.
fn shown(app: &mut App) -> [String; 3] {
    let world = app.world_mut();
    let mut shown = <[String; 3]>::default();
    for (part, text) in world.query::<(&CommunicationPart, &Text)>().iter(world) {
        let place = match part {
            CommunicationPart::Ignored => 0,
            CommunicationPart::Allowed => 1,
            CommunicationPart::Blacklist => 2,
        };
        shown[place].clone_from(&text.0);
    }
    shown
}

/// Waits until the window shows these lists and holds these marks.
fn holds(client: &mut Client, wanted: &Lists) -> TestResult {
    let read = [
        wanted.ignored.join("\n"),
        wanted.allowed.join("\n"),
        format!("Blacklist: {}", wanted.blocked.join(", ")),
    ];
    let mut last = None;
    client
        .wait("the lists of the window", |app| {
            last = lists(app).map(|lists| (lists, shown(app)));
            last.as_ref()
                .is_some_and(|(lists, shown)| lists == wanted && *shown == read)
        })
        .map_err(|error| format!("{error}: {last:?} for {wanted:?}").into())
}

/// Ends the client once the settings hold what the window holds and are on the disk.
fn quit(mut live: Live) -> TestResult {
    live.client.wait("the lists saved", |app| {
        let settings = &app.world().non_send::<HostOwner>().settings;
        let saved = &settings.preferences.console.communication;
        !settings.preference_save_pending()
            && Live::play(app).is_some_and(|play| {
                let lists = play.link.chat_panel().console.communication;
                saved.changed(&lists).is_none()
            })
    })
}

#[test]
fn the_lists_and_the_marks_stay_after_a_restart() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let folder = tempfile::tempdir()?;
            let path = folder.path().join("preferences.json");
            let mut now = Lists {
                marks: [false, false, true, true, false],
                ..Lists::default()
            };
            let mut live = started(size, &path)?;
            holds(&mut live.client, &now)?;
            fill(&mut live.client, 0, "Bryn")?;
            fill(&mut live.client, 1, "Elane")?;
            now.ignored = some("Bryn");
            press(&mut live.client, 0, &now)?;
            now.allowed = some("Elane");
            press(&mut live.client, 1, &now)?;
            now.blocked = some("Bryn");
            press(&mut live.client, 2, &now)?;
            for (mark, number) in (4..=8).enumerate() {
                now.marks[mark] = !now.marks[mark];
                press(&mut live.client, number, &now)?;
            }
            quit(live)?;

            holds(&mut started(size, &path)?.client, &now)?;
        }
        Ok(())
    })
}

#[test]
fn a_name_taken_off_the_ignore_list_stays_off_after_a_restart() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        let mut now = Lists {
            marks: [false, false, true, true, false],
            ..Lists::default()
        };
        let mut live = started(SIZES[0], &path)?;
        for name in ["Bryn", "Elane"] {
            fill(&mut live.client, 0, name)?;
            now.ignored.push(name.to_owned());
            press(&mut live.client, 0, &now)?;
        }
        quit(live)?;

        let mut live = started(SIZES[0], &path)?;
        holds(&mut live.client, &now)?;
        fill(&mut live.client, 0, "Bryn")?;
        now.ignored = some("Elane");
        press(&mut live.client, 9, &now)?;
        quit(live)?;

        holds(&mut started(SIZES[0], &path)?.client, &now)
    })
}

#[test]
fn a_settings_file_from_before_the_saved_lists_still_loads() -> TestResult {
    scenario(|| {
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("preferences.json");
        SettingsState::new(None).export_to(&path)?;
        let mut file: serde_json::Value = serde_json::from_slice(&std::fs::read(&path)?)?;
        let console = file["console"].as_object_mut().ok_or("no console")?;
        console.remove("communication").ok_or("no saved lists")?;
        console.insert("seconds".into(), true.into());
        std::fs::write(&path, serde_json::to_vec(&file)?)?;

        let mut now = Lists {
            marks: [false, false, true, true, false],
            ..Lists::default()
        };
        let mut live = started(SIZES[0], &path)?;
        holds(&mut live.client, &now)?;
        let settings = &live.client.app.world().non_send::<HostOwner>().settings;
        assert!(
            settings.preferences.console.seconds,
            "{}",
            settings.feedback
        );
        fill(&mut live.client, 0, "Bryn")?;
        now.ignored = some("Bryn");
        press(&mut live.client, 0, &now)?;
        quit(live)?;

        holds(&mut started(SIZES[0], &path)?.client, &now)
    })
}

#[test]
fn the_window_has_two_columns_of_framed_check_rows_as_the_original() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let folder = tempfile::tempdir()?;
            let mut live = started(size, &folder.path().join("preferences.json"))?;
            let mut place = |number: usize| {
                live.client
                    .shown("a control of the lists", |app| button(app, Some(number)))
                    .map(|(_, place)| place)
            };
            let [ignore, allow] = [place(6)?, place(7)?];
            assert_eq!(ignore.size(), Vec2::new(264., 22.));
            assert_eq!(allow.size(), Vec2::new(264., 22.));
            assert_eq!(allow.min.x - ignore.min.x, 274.);
            // Yelling comes before the private messages.
            assert_eq!(place(4)?.min.y - place(5)?.min.y, 27.);
            for number in [0, 1, 9, 10] {
                assert_eq!(place(number)?.size(), Vec2::new(43., 20.));
            }
            assert_eq!(place(10)?.max.x, allow.max.x);
        }
        Ok(())
    })
}
