//! The Exiva window: who may find the character, by group and by name.
use super::{guild::GUILD, *};
use crate::{
    bevy_shell::click_harness::{SIZES, options_page::named, scenario},
    combat_input::PlayCommand,
};
use oteryn_protocol_oteryn::exiva::PlayerList;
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
            reads(&mut client, "(2/100)")?;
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
        reads(&mut client, "(2/100)")?;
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
        reads(&mut client, "(2/100)")?;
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
        reads(&mut client, "Guilds you know")?;
        client.drain();
        press(&mut client, "Allow guild")?;
        reads(&mut client, "Choose a guild from the list first")?;
        pick(&mut client, "Black Thorn")?;
        press(&mut client, "Allow guild")?;
        assert_eq!(sent(&mut client)?, [&[3][..], &GUILD].concat());
        answer(&client, 2)?;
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
            reads(&mut client, "(2/100)")?;
        }
        Ok(())
    })
}
