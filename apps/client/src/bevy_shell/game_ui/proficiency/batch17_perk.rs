//! A perk build of one of two weapons picked and applied by the player's mouse over a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault, visible_texts},
};
use oteryn_client_runtime::weapon_proficiency::{
    COMMAND_TYPE_PROFICIENCY_BROWSE, COMMAND_TYPE_PROFICIENCY_CATALOGUE,
    COMMAND_TYPE_PROFICIENCY_SELECT_PERK, ProficiencyCatalogueEntry, ProficiencyCatalogueLevel,
    ProficiencyCataloguePage, ProficiencyPage, ProficiencyRow, SelectPerkReply, SelectPerkRequest,
    SelectPerkResult,
};
use std::num::NonZeroU32;

/// The definition and name of each weapon; the second one is played.
const WEAPONS: [(NonZeroU32, &str); 2] = [
    (NonZeroU32::MIN, "Sun Blade"),
    (NonZeroU32::MIN.saturating_add(640), "Frost Axe"),
];
const AXE: NonZeroU32 = WEAPONS[1].0;
/// Enough for the first two perk levels.
const EXPERIENCE: u32 = 700;
const THRESHOLDS: [u32; 9] = [100, 500, 1500, 4000, 9000, 18000, 32000, 50000, 80000];
const PERKS: [&[&str]; 3] = [
    &["Attack +1", "Axe Fighting +1"],
    &["Life leech 2%", "Mana leech 1%", "Critical 4%"],
    &["Armor +2"],
];

/// The committed perks of each weapon.
struct Tracks {
    selections: [[Option<u8>; 3]; 2],
    /// Whether the character stands in a protection zone, which changing a perk needs.
    safe: bool,
}

impl Tracks {
    /// The catalogue of the core dispatch's gameplay_transport/weapon_proficiency.rs, the rows
    /// and the selection result of the progression dispatch's weapon_proficiency_select.rs.
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        let reply = match kind {
            COMMAND_TYPE_PROFICIENCY_CATALOGUE if payload == [0; 4] => ProficiencyCataloguePage {
                offset: 0,
                total: 2,
                entries: WEAPONS
                    .iter()
                    .zip(self.selections)
                    .map(
                        |((definition, name), selections)| ProficiencyCatalogueEntry {
                            definition: definition.get(),
                            weapon: "test:weapon".into(),
                            name: (*name).into(),
                            experience: EXPERIENCE,
                            thresholds: THRESHOLDS,
                            levels: PERKS
                                .iter()
                                .zip(selections)
                                .map(|(perks, selected)| ProficiencyCatalogueLevel {
                                    selected,
                                    perks: perks.iter().map(|perk| (*perk).to_owned()).collect(),
                                })
                                .collect(),
                        },
                    )
                    .collect(),
            }
            .encode(),
            COMMAND_TYPE_PROFICIENCY_BROWSE if payload == [0; 4] => ProficiencyPage {
                offset: 0,
                total: 2,
                rows: WEAPONS
                    .iter()
                    .zip(self.selections)
                    .map(|((definition, name), selections)| ProficiencyRow {
                        definition: *definition,
                        name: (*name).into(),
                        experience: EXPERIENCE,
                        level: 2,
                        selections: selections.into(),
                    })
                    .collect(),
            }
            .encode(),
            COMMAND_TYPE_PROFICIENCY_SELECT_PERK => self.select(payload)?.encode(),
            _ => return Ok(Answer::reject(Vec::new())),
        };
        reply
            .map(Answer::accept)
            .ok_or_else(|| "the reply is out of bounds".into())
    }

    fn select(&mut self, payload: &[u8]) -> Result<SelectPerkReply, String> {
        let request = SelectPerkRequest::decode(payload).ok_or("no selection")?;
        let weapon = WEAPONS
            .iter()
            .position(|(definition, _)| *definition == request.definition)
            .ok_or("unknown weapon")?;
        let track = &mut self.selections[weapon];
        let level = track
            .get_mut(usize::from(request.level))
            .ok_or_else(|| fault(request))?;
        let result = if level.is_some() && !self.safe {
            // The next request comes from the protection zone.
            self.safe = true;
            SelectPerkResult::NotInProtectionZone
        } else {
            *level = request.perk;
            SelectPerkResult::Accepted
        };
        Ok(SelectPerkReply {
            result,
            selections: track.to_vec(),
        })
    }
}

/// The bytes that select this perk of the axe.
fn choice(level: u8, perk: u8) -> [u8; 6] {
    SelectPerkRequest {
        definition: AXE,
        level,
        perk: Some(perk),
    }
    .encode()
}

/// Waits until exactly these perks carry the mark of a selected one.
fn selected(played: &mut Played, perks: &[&str]) -> TestResult {
    played.texts(&format!("the selected perks {perks:?}"), |texts| {
        PERKS.iter().flat_map(|level| level.iter()).all(|perk| {
            let marked = format!("Selected: {perk}");
            perks.contains(perk) == texts.contains(&marked)
        })
    })
}

#[test]
fn the_perk_build_of_the_chosen_weapon_is_applied_level_by_level() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut tracks = Tracks {
                selections: [[Some(1), None, None], [None, Some(0), None]],
                safe: false,
            };
            let mut played = Played::new(size, &[4, 6, 195], &[], move |kind, payload| {
                tracks.answer(kind, payload)
            })?;
            played.open("proficiency")?;
            played.client.option_press("Frost Axe", |app| {
                let caption = visible_texts(app)
                    .into_iter()
                    .find(|text| text.starts_with("Frost Axe — Level 2\n"))?;
                button_captioned(app, &caption)
            })?;
            selected(&mut played, &["Life leech 2%"])?;

            played.press("Axe Fighting +1")?;
            played.press("Critical 4%")?;
            selected(&mut played, &["Axe Fighting +1", "Critical 4%"])?;
            let early = played.unread(COMMAND_TYPE_PROFICIENCY_SELECT_PERK);
            assert!(early.is_empty(), "sent before Apply: {early:?}");

            // The free level is taken; the taken one cannot change outside a protection zone.
            played.press("Apply draft")?;
            for wanted in [choice(0, 1), choice(1, 2)] {
                assert_eq!(played.sent(COMMAND_TYPE_PROFICIENCY_SELECT_PERK)?, wanted);
            }
            played.reads("The server did not confirm the draft")?;
            played.press("Reset draft")?;
            selected(&mut played, &["Axe Fighting +1", "Life leech 2%"])?;

            played.press("Critical 4%")?;
            played.press("Apply draft")?;
            assert_eq!(
                played.sent(COMMAND_TYPE_PROFICIENCY_SELECT_PERK)?,
                choice(1, 2)
            );
            played.reads("Draft confirmed by the server.")?;
            selected(&mut played, &["Axe Fighting +1", "Critical 4%"])?;
            let more = played.unread(COMMAND_TYPE_PROFICIENCY_SELECT_PERK);
            assert!(more.is_empty(), "sent twice: {more:?}");
        }
        Ok(())
    })
}
