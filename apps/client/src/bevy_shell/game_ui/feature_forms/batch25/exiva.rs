//! The Exiva window: who may find the character, by group and by name.
use super::*;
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
            press(&mut client, "Allow own party")?;
            assert_eq!(sent(&mut client)?, vec![0, 2 ^ 8]);
            answer(&client, 3)?;
            client.wait("everyone", |app| {
                button(app, Some(3))
                    .is_some_and(|row| app.world().get::<bevy::ui::Checked>(row).is_some())
            })?;
            // The chosen radio row stays chosen; the next change is the first thing sent.
            client.drain();
            client.option_press("everyone", |app| button(app, Some(3)))?;
            press(&mut client, "Allow own party")?;
            assert_eq!(sent(&mut client)?, vec![0, 3 ^ 8]);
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
