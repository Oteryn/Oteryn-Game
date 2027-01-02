//! The Character information window: the own numbers, and a title picked from the list.
use super::{field, fill, fits, press, reads, shows};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        feature_forms::{choose_row, shown_lines},
        live_client_tests::{
            Live,
            batch17_script::{Answer, Played},
        },
    },
};
use bevy::text::EditableText;
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_V1, COMMAND_TYPE_CHARACTER_INFO, CharacterTitle,
};

/// The operation byte of a selection.
const SELECT: u8 = 3;

#[test]
fn the_own_numbers_are_a_table_and_a_picked_title_is_worn() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let title = CharacterTitle::BossHunter;
            let mut played = Played::new(
                size,
                &[6, CAPABILITY_CHARACTER_INFO_V1],
                &[],
                move |kind, payload| {
                    Ok(match payload {
                        _ if kind != COMMAND_TYPE_CHARACTER_INFO => Answer::reject(Vec::new()),
                        [0, ..] => {
                            let mut reply = vec![0];
                            for value in [37_i64, 120_500, 4, 6, 12, 3, 1, 0] {
                                reply.extend(value.to_le_bytes());
                            }
                            reply.extend([0, 0, 0, 0, 1, title.id(), 0]);
                            Answer::accept(reply)
                        }
                        [SELECT, _] => {
                            Answer::accept([&[SELECT][..], &4_u64.to_le_bytes()].concat())
                        }
                        _ => Answer::reject(Vec::new()),
                    })
                },
            )?;
            played.client.press_chord("Ctrl+Alt+J")?;
            press(&mut played.client, "Self")?;
            shows(
                &mut played.client,
                &[
                    "Level | 37",
                    "Experience | 120500",
                    "Carried items | 12",
                    "Title | Boss Hunter",
                    "Selected title | None",
                    "No title",
                    "Boss Hunter | Earned | ",
                ],
            )?;
            fits(&mut played.client, 460.)?;

            // The banners read the titles on their own; the typed page stays in the window.
            fill(&mut played.client, 1, "7")?;
            press(&mut played.client, "Self")?;
            reads(&mut played.client, "Character information updated")?;
            played.client.link()?.refresh_own_character_titles();
            played.client.wait("the titles read again", |app| {
                Live::play(app).is_some_and(|play| !play.link.character_info_panel().pending)
            })?;
            played.client.app.update();
            let size = field(&mut played.client.app, 1).ok_or("no page size")?;
            let typed = played.client.app.world().get::<EditableText>(size);
            assert_eq!(typed.ok_or("no text")?.value().to_string(), "7");

            // The rows of the titles stand after the table in the window's lines.
            let lines = shown_lines(played.client.app.world());
            let place = |name: &str| lines.iter().position(|line| line == name);
            let first = place("No title").ok_or("no titles")?;
            let row = place("Boss Hunter | Earned | ").ok_or("no such title")?;
            assert!(choose_row(&mut played.client.app, 1, row - first));
            press(&mut played.client, "Select")?;
            loop {
                if let [SELECT, id] = played.sent(COMMAND_TYPE_CHARACTER_INFO)?[..] {
                    assert_eq!(id, title.id());
                    break;
                }
            }
            shows(&mut played.client, &["Boss Hunter | Earned | Selected"])?;
        }
        Ok(())
    })
}
