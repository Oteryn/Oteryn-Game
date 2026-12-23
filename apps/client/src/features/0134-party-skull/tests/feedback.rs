use super::*;
use crate::play::{mailbox::lock, play_channel};

#[test]
fn the_icon_poll_keeps_the_pvp_feedback_of_an_open_window() -> Result<(), Box<dyn std::error::Error>>
{
    let (link, mut commands, _outbox) = play_channel();
    {
        let panel = &mut lock(&link.mailbox).properties.party_skull;
        panel.selected = true;
        panel.open = true;
        panel.feedback = "PvP status updated".into();
    }
    link.party_skull_request(Intent::Query);
    let crate::combat_input::PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("icon query".into());
    };
    assert_eq!(link.party_skull_panel().feedback, "PvP status updated");
    let reply = GatedCommandResult {
        command_id: 1,
        status: CommandStatus::Accepted,
        server_sequence: 1,
        payload: wire::encode_party_icons(&[]).map_err(|error| format!("{error:?}"))?,
    };
    apply_to_mailbox(&mut lock(&link.mailbox), &query, &reply);
    assert_eq!(link.party_skull_panel().feedback, "PvP status updated");

    // A PvP request during the next poll leaves no waiting text behind its reply.
    link.party_skull_request(Intent::Query);
    let crate::combat_input::PlayCommand::Feature(query) = commands.try_recv()? else {
        return Err("icon query".into());
    };
    link.party_skull_request(Intent::PvpStatus);
    assert_eq!(link.party_skull_panel().feedback, "Waiting for the server");
    // The language changes before the poll is answered.
    oteryn_client_ui::localization::with_language(
        oteryn_client_ui::localization::Language::Sv,
        || apply_to_mailbox(&mut lock(&link.mailbox), &query, &reply),
    );
    assert_eq!(link.party_skull_panel().feedback, "");
    Ok(())
}
