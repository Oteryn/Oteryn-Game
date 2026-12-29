//! The second slot of the second weapon modified, ranked, reshaped and cleared by the player's
//! mouse over a real session.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault, visible_texts},
};
use oteryn_client_runtime::{
    weapon_proficiency::{
        COMMAND_TYPE_PROFICIENCY_BROWSE, COMMAND_TYPE_PROFICIENCY_CATALOGUE,
        COMMAND_TYPE_PROFICIENCY_CLEAR, COMMAND_TYPE_PROFICIENCY_MODIFY,
        COMMAND_TYPE_PROFICIENCY_ORB_RANK, COMMAND_TYPE_PROFICIENCY_RANK_UP,
        COMMAND_TYPE_PROFICIENCY_RESHAPE_CHOOSE, COMMAND_TYPE_PROFICIENCY_RESHAPE_OFFER,
        ModificationOperation, ModificationReply, ModificationRequest, ModificationResult,
        ModifiedSlot, ProficiencyCatalogueEntry, ProficiencyCatalogueLevel,
        ProficiencyCataloguePage, ProficiencyPage, ProficiencyRow,
    },
    weapon_proficiency_state::{
        COMMAND_TYPE_WEAPON_PROFICIENCY_STATE, Slot, State, decode_request,
    },
};
use std::num::NonZeroU32;

/// The definition and name of each weapon; the second one is shaped.
const WEAPONS: [(NonZeroU32, &str); 2] = [
    (NonZeroU32::MIN, "Sun Blade"),
    (NonZeroU32::MIN.saturating_add(640), "Frost Axe"),
];
const AXE: NonZeroU32 = WEAPONS[1].0;
/// Enough for the first two perk levels.
const EXPERIENCE: u32 = 700;
const THRESHOLDS: [u32; 9] = [100, 500, 1500, 4000, 9000, 18000, 32000, 50000, 80000];
const PERKS: [&str; 2] = ["Attack +1", "Life leech 2%"];
const OFFERS: [&str; 3] = ["Armor +1", "Mana leech 1%", "Critical 4%"];
const CHANGES: [u32; 6] = [
    COMMAND_TYPE_PROFICIENCY_MODIFY,
    COMMAND_TYPE_PROFICIENCY_RANK_UP,
    COMMAND_TYPE_PROFICIENCY_ORB_RANK,
    COMMAND_TYPE_PROFICIENCY_RESHAPE_OFFER,
    COMMAND_TYPE_PROFICIENCY_RESHAPE_CHOOSE,
    COMMAND_TYPE_PROFICIENCY_CLEAR,
];

/// The modification of the axe's second slot: rank and perk, and whether an offer is open.
#[derive(Clone, Copy)]
struct Shape {
    rank: u8,
    perk: &'static str,
    offered: bool,
}

struct Track {
    revision: u64,
    second: Option<Shape>,
    orbs: u32,
}

impl Track {
    /// The catalogue of the core dispatch's gameplay_transport/weapon_proficiency.rs; the rows,
    /// the slot state and the change results of the progression dispatch's
    /// weapon_proficiency_select.rs, weapon_proficiency_state.rs and
    /// weapon_proficiency_select/modify.rs.
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        let reply = match kind {
            COMMAND_TYPE_PROFICIENCY_CATALOGUE if payload == [0; 4] => ProficiencyCataloguePage {
                offset: 0,
                total: 2,
                entries: WEAPONS
                    .iter()
                    .map(|(definition, name)| ProficiencyCatalogueEntry {
                        definition: definition.get(),
                        weapon: "test:weapon".into(),
                        name: (*name).into(),
                        experience: EXPERIENCE,
                        thresholds: THRESHOLDS,
                        levels: PERKS
                            .iter()
                            .map(|perk| ProficiencyCatalogueLevel {
                                selected: Some(0),
                                perks: vec![(*perk).into()],
                            })
                            .collect(),
                    })
                    .collect(),
            }
            .encode(),
            COMMAND_TYPE_PROFICIENCY_BROWSE if payload == [0; 4] => ProficiencyPage {
                offset: 0,
                total: 2,
                rows: WEAPONS
                    .iter()
                    .map(|(definition, name)| ProficiencyRow {
                        definition: *definition,
                        name: (*name).into(),
                        experience: EXPERIENCE,
                        level: 2,
                        selections: vec![Some(0), Some(0)],
                    })
                    .collect(),
            }
            .encode(),
            COMMAND_TYPE_WEAPON_PROFICIENCY_STATE => self
                .state(decode_request(payload).ok_or("no weapon")?)
                .encode(),
            kind if CHANGES.contains(&kind) => {
                let request =
                    ModificationRequest::decode(kind, payload).ok_or("a malformed change")?;
                return Ok(Answer::accept(self.change(request)?.encode()));
            }
            _ => return Ok(Answer::reject(Vec::new())),
        };
        reply
            .map(Answer::accept)
            .ok_or_else(|| "the reply is out of bounds".into())
    }

    /// Both weapons have a first slot; the second slot belongs to the axe.
    fn state(&self, definition: u32) -> State {
        let axe = definition == AXE.get();
        State {
            definition,
            revision: if axe { self.revision } else { 70 },
            slots: [
                Some(slot(0, 5, "Attack +6", &[])),
                self.second.filter(|_| axe).map(|shape| {
                    let offers = if shape.offered { &OFFERS[..] } else { &[] };
                    slot(1, shape.rank, shape.perk, offers)
                }),
            ],
            modify_dust: [10, 20],
            rank_dust: [5; 10],
            reshape_dust: 40,
            clear_dust: 15,
            orbs: self.orbs,
        }
    }

    fn change(&mut self, request: ModificationRequest) -> Result<ModificationReply, String> {
        if (request.definition, request.slot, request.expected_revision) != (AXE, 2, self.revision)
        {
            return Err(fault(request));
        }
        let mut shape = self.second.unwrap_or(Shape {
            rank: 0,
            perk: PERKS[1],
            offered: false,
        });
        match request.operation {
            ModificationOperation::Modify { .. } | ModificationOperation::Clear => {}
            ModificationOperation::RankUp => shape.rank += 1,
            ModificationOperation::OrbRank if self.orbs == 0 => {
                // The next request comes with an orb in the backpack.
                self.orbs = 1;
                return Ok(ModificationReply {
                    result: ModificationResult::NoOrb,
                    slot: None,
                });
            }
            ModificationOperation::OrbRank => {
                self.orbs = 0;
                shape.rank += 1;
            }
            ModificationOperation::ReshapeOffer => shape.offered = true,
            ModificationOperation::ReshapeChoose { choice } => {
                shape.offered = false;
                shape.perk = choice
                    .and_then(|choice| OFFERS.get(usize::from(choice)).copied())
                    .ok_or_else(|| fault(request))?;
            }
        }
        self.second = (request.operation != ModificationOperation::Clear).then_some(shape);
        self.revision += 1;
        Ok(ModificationReply {
            result: ModificationResult::Accepted,
            slot: self.second.map(|shape| ModifiedSlot {
                level: 1,
                entry_index: 0,
                rank: shape.rank,
                pending_offer: shape.offered.then_some([1, 2, 3]),
            }),
        })
    }
}

fn slot(level: u8, rank: u8, perk: &str, offers: &[&str]) -> Slot {
    Slot {
        level,
        rank,
        current: perk.into(),
        next: format!("{perk} next"),
        maximum: format!("{perk} maximum"),
        offers: offers.iter().map(|offer| (*offer).into()).collect(),
    }
}

/// The next change must be this one for the axe's second slot on this revision, and the server
/// must have heard no other change.
fn changed(played: &mut Played, revision: u64, operation: ModificationOperation) -> TestResult {
    let expected = ModificationRequest {
        definition: AXE,
        slot: 2,
        operation,
        expected_revision: revision,
    };
    assert_eq!(played.sent(operation.command_type())?, expected.encode());
    quiet(played);
    Ok(())
}

fn quiet(played: &Played) {
    for kind in CHANGES {
        let more = played.unread(kind);
        assert!(more.is_empty(), "command {kind} not asked for: {more:?}");
    }
}

/// Waits until the chosen second slot reads so on this revision.
fn second(played: &mut Played, revision: u64, slot: &str) -> TestResult {
    let revision = format!("Shaping (revision {revision})");
    let slot = format!("> Slot 2: {slot}");
    played.texts(&slot, |texts| {
        texts.contains(&revision) && texts.iter().any(|text| text.starts_with(&slot))
    })
}

#[test]
fn the_second_slot_of_the_chosen_weapon_is_shaped_and_cleared_only_after_confirmation() -> TestResult
{
    scenario(|| {
        for size in SIZES {
            let mut track = Track {
                revision: 30,
                second: None,
                orbs: 0,
            };
            let mut played = Played::new(size, &[4, 6, 195, 448], &[], move |kind, payload| {
                track.answer(kind, payload)
            })?;
            played.open("proficiency")?;
            played.client.option_press("Frost Axe", |app| {
                let caption = visible_texts(app)
                    .into_iter()
                    .find(|text| text.starts_with("Frost Axe — Level 2\n"))?;
                button_captioned(app, &caption)
            })?;
            played.press("Select slot 2")?;
            second(&mut played, 30, "empty")?;

            played.press("Modify slot with level 2 perk")?;
            changed(&mut played, 30, ModificationOperation::Modify { level: 1 })?;
            second(&mut played, 31, "level 2, rank 0\nCurrent: Life leech 2%\n")?;
            played.press("Rank up")?;
            changed(&mut played, 31, ModificationOperation::RankUp)?;
            second(&mut played, 32, "level 2, rank 1\n")?;

            // Without an orb the rank stays; the next try has one.
            played.press("Rank up with orb")?;
            changed(&mut played, 32, ModificationOperation::OrbRank)?;
            played.reads("Modification: NoOrb")?;
            second(&mut played, 32, "level 2, rank 1\n")?;
            played.press("Rank up with orb")?;
            changed(&mut played, 32, ModificationOperation::OrbRank)?;
            second(&mut played, 33, "level 2, rank 2\n")?;

            played.press("Request reshape offers")?;
            changed(&mut played, 33, ModificationOperation::ReshapeOffer)?;
            second(&mut played, 34, "level 2, rank 2\nCurrent: Life leech 2%\n")?;
            played.press("Offer 3: Critical 4%")?;
            played.reads("Chosen: Offer 3: Critical 4%")?;
            quiet(&played);
            played.press("Choose selected offer")?;
            let choice = ModificationOperation::ReshapeChoose { choice: Some(2) };
            changed(&mut played, 34, choice)?;
            second(&mut played, 35, "level 2, rank 2\nCurrent: Critical 4%\n")?;

            // Clear asks first and Cancel keeps the slot.
            let confirm = "Confirm clear (15 clear dust)";
            played.press("Clear slot")?;
            played.reads(confirm)?;
            played.press("Cancel clear")?;
            played.reads("Clear slot")?;
            quiet(&played);
            played.press("Clear slot")?;
            played.press(confirm)?;
            changed(&mut played, 35, ModificationOperation::Clear)?;
            second(&mut played, 36, "empty")?;
            quiet(&played);
        }
        Ok(())
    })
}
