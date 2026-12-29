//! The Character titles window: its key, the search, a title of a shown row and no title.
use super::{fill, press, reads};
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
            reads(&mut played.client, "\n1. Adept Armorer — Locked\n")?;
            fill(&mut played.client, 0, "HUNTER")?;
            press(&mut played.client, "Apply search")?;
            reads(
                &mut played.client,
                "\n1. Blood Moon Hunter — Locked\n2. Boss Hunter — Earned\n\
                 3. Feared Bountyhunter — Locked\n4. Ghosthunter — Locked\n\
                 5. Manhunter — Locked\n6. Midnight Hunter — Earned",
            )?;
            fill(&mut played.client, 1, "2")?;
            press(&mut played.client, "Apply search")?;
            reads(
                &mut played.client,
                "\n1. Boss Hunter — Earned\n2. Midnight Hunter — Earned",
            )?;

            fill(&mut played.client, 2, "2")?;
            press(&mut played.client, "Use selected")?;
            assert_eq!(selected(&mut played)?, CharacterTitle::MidnightHunter.id());
            let shown = "Midnight Hunter\nCharacter information updated\n\
                           1. Boss Hunter — Earned\n2. Midnight Hunter — Earned — Selected";
            reads(&mut played.client, shown)?;

            fill(&mut played.client, 2, "1")?;
            press(&mut played.client, "Use selected")?;
            assert_eq!(selected(&mut played)?, CharacterTitle::BossHunter.id());
            let refused = shown.replace("Character information updated", "Locked or ineligible");
            reads(&mut played.client, &refused)?;
            // `feed` of `banner_queue.rs` reads the titles again every ten seconds.
            played.client.link()?.refresh_own_character_titles();
            played.client.wait("the titles read again", |app| {
                Live::play(app).is_some_and(|play| !play.link.character_info_panel().pending)
            })?;
            reads(&mut played.client, &refused)?;

            press(&mut played.client, "Clear selection")?;
            assert_eq!(selected(&mut played)?, 0);
            reads(
                &mut played.client,
                "None\nCharacter information updated\n\
                 1. Boss Hunter — Earned\n2. Midnight Hunter — Earned",
            )?;
        }
        Ok(())
    })
}
