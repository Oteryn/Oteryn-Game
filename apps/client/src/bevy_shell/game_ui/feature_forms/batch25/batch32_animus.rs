//! The Animus Mastery window: its pages, a refused page and the way back.
use super::{press, reads, turns};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch17_script::{Answer, Played},
    },
};
use oteryn_protocol_oteryn::animus_mastery::{
    COMMAND_TYPE_ANIMUS_MASTERY_QUERY, COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY, encode_page,
    encode_xp_page,
};

const SPECIES: u16 = 51;
/// `CONFIG_ANIMUS_MASTERY`: 200 basis points and 10 more for every ten of the 51 species.
const BONUS: u16 = 250;

/// One page as `animus_mastery_page` (`dispatch-progression`) cuts it from the sorted keys.
fn page(offset: u16, with_bonus: bool) -> Option<Vec<u8>> {
    let keys: Vec<String> = (offset..SPECIES.min(offset + 50))
        .map(|species| format!("oteryn:creature.species{species:03}"))
        .collect();
    if with_bonus {
        encode_xp_page(BONUS, SPECIES, &keys)
    } else {
        encode_page(SPECIES, &keys)
    }
}

/// The answer of `routing/animus_mastery.rs`; the first query past the first page finds no owner.
fn answer(refused: &mut bool, payload: &[u8], with_bonus: bool) -> Result<Answer, String> {
    let [0, low, high, 50] = *payload else {
        return Err(format!("no page of 50: {payload:?}"));
    };
    let offset = u16::from_le_bytes([low, high]);
    if offset > 0 && !*refused {
        *refused = true;
        return Ok(Answer::reject(Vec::new()));
    }
    page(offset, with_bonus)
        .map(Answer::accept)
        .ok_or_else(|| "no page".into())
}

#[test]
fn the_pages_of_completed_species_turn_and_a_refused_page_keeps_the_list() -> TestResult {
    const LEGACY: &[u32] = &[168];
    const WITH_BONUS: &[u32] = &[168, 613];
    scenario(|| {
        for (size, capabilities, query) in [
            (SIZES[0], LEGACY, COMMAND_TYPE_ANIMUS_MASTERY_QUERY),
            (SIZES[1], WITH_BONUS, COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY),
        ] {
            let with_bonus = query == COMMAND_TYPE_ANIMUS_MASTERY_XP_QUERY;
            let mut refused = false;
            let mut played = Played::new(size, capabilities, &[], move |kind, payload| {
                if kind != query {
                    return Err("not the query of this session".into());
                }
                answer(&mut refused, payload, with_bonus)
            })?;
            played.client.wait("the Animus Mastery session", |app| {
                Live::play(app).is_some_and(|play| play.link.animus_panel().selected)
            })?;
            played.client.press_chord("Ctrl+Alt+Shift+A")?;
            assert_eq!(played.sent(query)?, [0, 0, 0, 50]);
            reads(&mut played.client, "Completed species: 51")?;
            reads(&mut played.client, "Species 1-50 of 51")?;
            if with_bonus {
                let line = "+2.50% XP for each mastered species";
                reads(&mut played.client, line)?;
            }
            turns(&mut played.client, "Previous", false)?;
            turns(&mut played.client, "Next", true)?;

            press(&mut played.client, "Next")?;
            assert_eq!(played.sent(query)?, [0, 50, 0, 50]);
            let refusal = "Animus request refused; refresh to try again";
            reads(&mut played.client, refusal)?;
            reads(&mut played.client, "Species 1-50 of 51")?;
            reads(&mut played.client, "species049")?;

            for (button, offset, shown, last) in [
                ("Next", 50, "Species 51-51 of 51", "species050"),
                ("Previous", 0, "Species 1-50 of 51", "species049"),
                ("Refresh", 0, "Species 1-50 of 51", "species049"),
            ] {
                press(&mut played.client, button)?;
                assert_eq!(played.sent(query)?, [0, offset, 0, 50], "{button}");
                reads(&mut played.client, shown)?;
                reads(&mut played.client, last)?;
                turns(&mut played.client, "Previous", offset > 0)?;
                turns(&mut played.client, "Next", offset == 0)?;
            }
            assert!(played.unread(query).is_empty());
        }
        Ok(())
    })
}
