//! The Exiva window: who may find the character, by group and by name.
use super::{guild::GUILD, *};
use crate::{
    bevy_shell::{
        click_harness::{SIZES, options_page::named, scenario},
        game_ui::live_client_tests::{
            Live,
            batch17_script::{Answer, Played},
        },
    },
    combat_input::PlayCommand,
};
use oteryn_protocol_oteryn::exiva::{
    CAPABILITY_EXIVA_SETTINGS_V1, COMMAND_TYPE_EXIVA_SETTINGS, PlayerList,
};
use oteryn_session::{CommandStatus, GatedCommandResult};

fn answer(client: &Client, modes: u8) -> TestResult {
    let list = PlayerList {
        modes,
        players: vec![([3; 16], "Alaric".into()), ([4; 16], "Berta".into())],
    };
    client.outbox.bevy_exiva_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: list.encode().ok_or("list")?,
    });
    Ok(())
}

/// The server's list of allowed guilds, which has the players' layout after its own number.
fn guilds(client: &Client, allowed: u8, guilds: &[([u8; 16], &str)]) -> TestResult {
    let players = guilds.iter().map(|(id, name)| (*id, (*name).into()));
    let list = PlayerList {
        modes: allowed,
        players: players.collect(),
    };
    let mut payload = list.encode().ok_or("guild list")?;
    payload[0] = 3;
    client.outbox.bevy_exiva_result(&GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload,
    });
    Ok(())
}

fn sent(client: &mut Client) -> TestResult<Vec<u8>> {
    client.command("exiva", |command| match command {
        PlayCommand::Exiva(payload) => Some(payload),
        _ => None,
    })
}

#[test]
fn a_player_is_picked_from_the_list_and_removed() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_feature_form_capabilities();
                Ok(())
            })?;
            let form = crate::play::FeatureForm::of_button("exiva").ok_or("form")?;
            client.link()?.bevy_feature_form_open(form);
            answer(&client, 2)?;
            reads(&mut client, "(2/200)")?;
            fits(&mut client, 450.)?;
            client.drain();
            pick(&mut client, "Berta")?;
            press(&mut client, "Remove selected")?;
            let mut remove = vec![2];
            remove.extend([4; 16]);
            assert_eq!(sent(&mut client)?, remove);
            answer(&client, 2)?;
            // A mark waits for Apply, and the other group's mark joins it.
            press_own(&mut client, "Allow own party")?;
            reads(&mut client, "Press Apply to save the marked permissions")?;
            press_own(&mut client, "Allow everyone")?;
            press_own(&mut client, "Allow everyone")?;
            press(&mut client, "Apply")?;
            // The first request since the marks: a mark is not sent by itself.
            assert_eq!(sent(&mut client)?, vec![0, 2 | 8 | 1]);
            answer(&client, 11)?;
            press_own(&mut client, "Allow only these groups and characters:")?;
            press(&mut client, "Apply")?;
            assert_eq!(sent(&mut client)?, vec![0, 2 | 8]);
            answer(&client, 10)?;
            press(&mut client, "Apply")?;
            reads(&mut client, "There is nothing to apply")?;
            press(&mut client, "Close")?;
            client.wait("closed", |app| window(app).is_none())?;
        }
        Ok(())
    })
}

#[test]
fn several_names_are_added_at_once_and_a_refused_one_is_told() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.bevy_feature_form_capabilities();
            Ok(())
        })?;
        let form = crate::play::FeatureForm::of_button("exiva").ok_or("form")?;
        client.link()?.bevy_feature_form_open(form);
        answer(&client, 2)?;
        reads(&mut client, "(2/200)")?;
        client.drain();
        fill(&mut client, 0, "Cedric, Dora")?;
        press(&mut client, "Add name")?;
        assert_eq!(sent(&mut client)?, b"\x06Cedric");
        assert_eq!(sent(&mut client)?, b"\x06Dora");
        client.outbox.bevy_exiva_result(&GatedCommandResult {
            command_id: 1,
            status: CommandStatus::Rejected,
            server_sequence: 1,
            payload: Vec::new(),
        });
        reads(&mut client, "Waiting for the server")?;
        answer(&client, 2)?;
        reads(&mut client, "The server refused: Cedric")
    })
}

#[test]
fn apply_sends_the_marks_and_the_pasted_names_together() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.bevy_feature_form_capabilities();
            Ok(())
        })?;
        let form = crate::play::FeatureForm::of_button("exiva").ok_or("form")?;
        client.link()?.bevy_feature_form_open(form);
        answer(&client, 2)?;
        reads(&mut client, "(2/200)")?;
        client.drain();
        press_own(&mut client, "Allow own guild")?;
        fill(&mut client, 0, "Cedric, Dora")?;
        press(&mut client, "Apply")?;
        assert_eq!(sent(&mut client)?, vec![0, 2 | 4]);
        assert_eq!(sent(&mut client)?, b"\x06Cedric");
        assert_eq!(sent(&mut client)?, b"\x06Dora");
        Ok(())
    })
}

#[test]
fn apply_does_not_add_a_removed_player_again() -> TestResult {
    scenario(|| {
        let mut list = PlayerList {
            modes: 2,
            players: Vec::new(),
        };
        let script = move |_: u32, payload: &[u8]| -> Result<Answer, String> {
            match payload {
                [5] => {
                    let list = list.encode().ok_or("no list")?;
                    return Ok(Answer::accept(list));
                }
                [6, name @ ..] if name != b"Dora" => {
                    let name = String::from_utf8_lossy(name).into_owned();
                    list.players.push(([3; 16], name));
                }
                [2, ..] => list.players.clear(),
                [0, modes] => list.modes = *modes,
                _ => return Ok(Answer::reject(Vec::new())),
            }
            Ok(Answer::accept(vec![1]))
        };
        let capabilities = [6, CAPABILITY_EXIVA_SETTINGS_V1];
        let mut played = Played::new(SIZES[0], &capabilities, &[], script)?;
        let client = &mut played.client;
        client.wait("the permissions of the session", |app| {
            Live::play(app).is_some_and(|play| play.link.exiva_panel().selected)
        })?;
        client.press_own_key("0147-exiva-settings-open")?;
        reads(client, "(0/200)")?;
        fill(client, 0, "Cedric, Dora, cedric")?;
        press(client, "Add name")?;
        reads(client, "The server refused: Dora")?;
        reads(client, "(1/200)")?;
        pick(client, "Cedric")?;
        press(client, "Remove selected")?;
        reads(client, "(0/200)")?;
        press_own(client, "Allow own party")?;
        press(client, "Apply")?;
        client.wait("the answers to Apply", |app| {
            Live::play(app).is_some_and(|play| {
                let panel = play.link.exiva_panel();
                !panel.pending && panel.list.is_some_and(|list| list.modes == 2 | 8)
            })
        })?;
        let mut names = played.unread(COMMAND_TYPE_EXIVA_SETTINGS);
        names.retain(|payload| payload.first() == Some(&6));
        // The refused name is asked for again; the removed one is not.
        assert_eq!(names, [&b"\x06Cedric"[..], b"\x06Dora", b"\x06Dora"]);
        reads(&mut played.client, "(0/200)")
    })
}

#[test]
fn a_guild_is_allowed_only_after_it_is_picked() -> TestResult {
    scenario(|| {
        let mut client = Client::new(SIZES[1], |_, outbox| {
            outbox.bevy_feature_form_capabilities();
            outbox.bevy_guild_invitation(GUILD, "Black Thorn");
            Ok(())
        })?;
        let form = crate::play::FeatureForm::of_button("exiva").ok_or("form")?;
        client.link()?.bevy_feature_form_open(form);
        answer(&client, 2)?;
        reads(&mut client, "does not tell which guilds you have allowed")?;
        client.drain();
        press(&mut client, "Allow guild")?;
        reads(&mut client, "Choose a guild from the list first")?;
        pick(&mut client, "Black Thorn")?;
        press(&mut client, "Allow guild")?;
        assert_eq!(sent(&mut client)?, b"\x08Black Thorn");
        guilds(&client, 0, &[(GUILD, "Black Thorn")])?;
        reads(&mut client, "(1/200)")?;
        press_own(&mut client, "Allow guild list")?;
        press(&mut client, "Apply")?;
        assert_eq!(sent(&mut client)?, [9, 1]);
        guilds(&client, 1, &[(GUILD, "Black Thorn")])?;
        press(&mut client, "Remove guild")?;
        assert_eq!(sent(&mut client)?, [&[4][..], &GUILD].concat());
        Ok(())
    })
}

#[test]
fn the_button_beside_the_ignore_list_of_the_chat_opens_the_window() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = Client::new(size, |_, outbox| {
                outbox.bevy_feature_form_capabilities();
                Ok(())
            })?;
            client.click("the Exiva button", |app| named(app, "chat.exiva"))?;
            client.wait("the Exiva window", |app| window(app).is_some())?;
            // The window asks the server for the lists on its own.
            assert_eq!(sent(&mut client)?, vec![5]);
            answer(&client, 2)?;
            reads(&mut client, "(2/200)")?;
        }
        Ok(())
    })
}
