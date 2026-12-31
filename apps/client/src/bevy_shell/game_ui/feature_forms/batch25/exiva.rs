//! The Exiva window: who may find the character, by group and by name.
use super::*;
use crate::{
    bevy_shell::click_harness::{SIZES, scenario},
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
