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

#[test]
fn a_polish_player_reads_the_party_window_in_polish_and_closes_it() -> Result {
    use crate::bevy_shell::{
        click_harness::player_keys::button_captioned,
        game_ui::live_client_tests::batch23_answers::text_where,
    };
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        with_language(Language::Pl, || {
            let mut client = Client::new(SIZES[0], |_, outbox| {
                outbox.bevy_party_selected(true, true, "Leader");
                Ok(())
            })?;
            client.link()?.open_party();
            client.drain();
            publish(&client.outbox, &state(), party::PartyDisposition::Ok)?;
            for caption in ["Członkowie", "Rycerze", "Odśwież"] {
                client.wait(caption, |app| {
                    text_where(app, |text| text == caption).is_some()
                })?;
            }
            let shared = |text: &str| text.starts_with("Wspólne doświadczenie: ");
            client.wait("the shared experience", |app| {
                text_where(app, shared).is_some()
            })?;
            for english in ["Members", "Knights", "Refresh"] {
                let app = &mut client.app;
                assert!(
                    text_where(app, |text| text == english).is_none(),
                    "{english}"
                );
            }
            client.option_press("Zamknij", |app| button_captioned(app, "Zamknij"))?;
            client.wait("the closed window", |app| {
                text_where(app, |text| text == "Członkowie").is_none()
            })
        })
    })
}
