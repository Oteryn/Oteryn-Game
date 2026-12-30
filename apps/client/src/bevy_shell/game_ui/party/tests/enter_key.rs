//! Enter on a member of the open Party window, over the whole client.
use super::*;
use crate::bevy_shell::click_harness::{Client, SIZES, scenario};

#[test]
fn enter_on_a_focused_member_selects_it_and_leaves_the_chat_off() -> Result {
    scenario(|| {
        let mut client = Client::new(SIZES[0], |_, outbox| {
            outbox.bevy_party_selected(true, true, "Leader");
            Ok(())
        })?;
        client.link()?.open_party();
        client.drain();
        publish(&client.outbox, &state(), party::PartyDisposition::Ok)?;
        client.enter_on("the second member", |app| {
            control_entity(app, |kind| matches!(kind, Kind::Member(2))).ok()
        })?;
        assert_eq!(client.link()?.party_panel().selected_member, Some(2));
        client.enter_opens_chat()
    })
}
