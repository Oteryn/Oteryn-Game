//! The Character titles window: its key, the search, a title of a shown row and no title.
use super::{fill, fits, pick, press, press_own, reads, shows};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played},
    },
};
use oteryn_protocol_oteryn::character_info::{
    CAPABILITY_CHARACTER_INFO_V1, CAPABILITY_TITLE_SELECTION_REFUSAL_V1,
    COMMAND_TYPE_CHARACTER_INFO, CharacterTitle, encode_ineligible_title,
};

/// The operation byte of a selection.
const SELECT: u8 = 3;
const EARNED: [CharacterTitle; 2] = [CharacterTitle::BossHunter, CharacterTitle::MidnightHunter];

/// The answers of the character info dispatch (97): the own summary with the earned titles, the
/// revision of a selection, and the title of a selection it refuses.
fn title_server(kind: u32, payload: &[u8], current: &mut u8) -> Answer {
    if kind != COMMAND_TYPE_CHARACTER_INFO {
        return Answer::reject(Vec::new());
    }
    match payload {
        [0, ..] => {
            let mut reply = vec![0; 69];
            reply.push(EARNED.len() as u8);
            reply.extend(EARNED.map(CharacterTitle::id));
            reply.push(*current);
            Answer::accept(reply)
        }
        // Lost since the window read the titles.
        [SELECT, id] if *id == CharacterTitle::BossHunter.id() => {
            Answer::reject(encode_ineligible_title(CharacterTitle::BossHunter).to_vec())
        }
        [SELECT, id] => {
            *current = *id;
            Answer::accept([&[SELECT][..], &4_u64.to_le_bytes()].concat())
        }
        _ => Answer::reject(Vec::new()),
    }
}

/// The next selection; the client reads the character on its own as well.
fn selected(played: &mut Played) -> TestResult<u8> {
    loop {
        if let [SELECT, id] = played.sent(COMMAND_TYPE_CHARACTER_INFO)?[..] {
            return Ok(id);
        }
    }
}

#[test]
fn the_title_of_the_shown_row_is_selected_and_cleared() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut current = 0;
            let mut played = Played::new(
                size,
                &[
                    6,
                    CAPABILITY_CHARACTER_INFO_V1,
                    CAPABILITY_TITLE_SELECTION_REFUSAL_V1,
                ],
                &[],
                move |kind, payload| Ok(title_server(kind, payload, &mut current)),
            )?;
            played.client.press_chord("Ctrl+Alt+Shift+Y")?;
            // Row one of the whole list is a title that the searches below do not show.
            shows(&mut played.client, &["Adept Armorer | Locked | "])?;
            fits(&mut played.client, 460.)?;
            fill(&mut played.client, 0, "HUNTER")?;
            press(&mut played.client, "Apply search")?;
            shows(
                &mut played.client,
                &[
                    "Blood Moon Hunter | Locked | ",
                    "Boss Hunter | Earned | ",
                    "Feared Bountyhunter | Locked | ",
                    "Ghosthunter | Locked | ",
                    "Manhunter | Locked | ",
                    "Midnight Hunter | Earned | ",
                ],
            )?;
            press_own(&mut played.client, "Earned")?;
            press(&mut played.client, "Apply search")?;
            shows(
                &mut played.client,
                &[
                    "Selected title: None",
                    "Boss Hunter | Earned | ",
                    "Midnight Hunter | Earned | ",
                ],
            )?;

            pick(&mut played.client, "Midnight Hunter")?;
            press(&mut played.client, "Use selected")?;
            assert_eq!(selected(&mut played)?, CharacterTitle::MidnightHunter.id());
            let shown = [
                "Selected title: Midnight Hunter",
                "Boss Hunter | Earned | ",
                "Midnight Hunter | Earned | Selected",
            ];
            shows(&mut played.client, &shown)?;
            reads(&mut played.client, "Character information updated")?;

            pick(&mut played.client, "Boss Hunter")?;
            press(&mut played.client, "Use selected")?;
            assert_eq!(selected(&mut played)?, CharacterTitle::BossHunter.id());
            reads(&mut played.client, "Locked or ineligible")?;
            shows(&mut played.client, &shown)?;
            // `feed` of `banner_queue.rs` reads the titles again every ten seconds.
            played.client.link()?.refresh_own_character_titles();
            played.client.wait("the titles read again", |app| {
                Live::play(app).is_some_and(|play| !play.link.character_info_panel().pending)
            })?;
            reads(&mut played.client, "Locked or ineligible")?;
            shows(&mut played.client, &shown)?;

            press(&mut played.client, "Clear selection")?;
            assert_eq!(selected(&mut played)?, 0);
            shows(
                &mut played.client,
                &[
                    "Selected title: None",
                    "Boss Hunter | Earned | ",
                    "Midnight Hunter | Earned | ",
                ],
            )?;
            reads(&mut played.client, "Character information updated")?;
        }
        Ok(())
    })
}
