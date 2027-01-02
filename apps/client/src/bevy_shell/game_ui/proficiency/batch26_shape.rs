//! The second slot of the second weapon modified, ranked, reshaped and cleared by the player's
//! mouse over a real session.
use super::{
    super::{Kind, Page, State as Window},
    window_clicks::{tap, weapon},
};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, scenario},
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
use oteryn_client_ui::weapon_proficiency::Intent;
use std::num::NonZeroU32;

/// The definition and name of each weapon; the second one is shaped.
const WEAPONS: [(NonZeroU32, &str); 2] = [
    (NonZeroU32::MIN, "Sun Blade"),
    (NonZeroU32::MIN.saturating_add(640), "Frost Axe"),
];
const AXE: NonZeroU32 = WEAPONS[1].0;
/// Enough for the first two perk levels.
const EXPERIENCE: u32 = 700;
/// The sword has a little more, so the window opens with it.
fn experience(definition: NonZeroU32) -> u32 {
    EXPERIENCE + u32::from(definition != AXE)
}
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
    /// Whether the orb went elsewhere once, before the window heard of it.
    missed: bool,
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
                        experience: experience(*definition),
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
                        experience: experience(*definition),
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
            ModificationOperation::RankUp => {
                // From here on the character carries an orb.
                self.orbs = 1;
                shape.rank += 1;
            }
            ModificationOperation::OrbRank if !self.missed => {
                self.missed = true;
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

/// Waits until the window shows this revision with the second slot chosen, which reads so.
fn second(played: &mut Played, revision: u64, lines: &[&str]) -> TestResult {
    played.wait(&format!("{lines:?} at revision {revision}"), |app| {
        let panel = app.world().resource::<Window>().snapshot.as_ref();
        let current = panel.is_some_and(|panel| {
            let shaping = panel.shaping.as_ref();
            panel.slot == 2
                && !panel.pending
                && shaping.is_some_and(|shaping| {
                    (shaping.definition, shaping.revision) == (AXE.get(), revision)
                })
        });
        let texts = visible_texts(app);
        current
            && lines
                .iter()
                .all(|line| texts.iter().any(|text| text == line))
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
                missed: false,
            };
            let mut played = Played::new(size, &[4, 6, 195, 448], &[], move |kind, payload| {
                track.answer(kind, payload)
            })?;
            played.open("proficiency")?;
            weapon(&mut played, "Frost Axe")?;
            let scale = {
                let app = &mut played.client.app;
                let item = named(app, "proficiency.item").ok_or("no item")?;
                let node = app.world().get::<bevy::ui::ComputedNode>(item);
                node.ok_or("no layout")?.inverse_scale_factor
            };
            // The page buttons stand between the weapon and the filters.
            let mut part = |name: &str| {
                let shown = played.client.shown(name, |app| named(app, name))?;
                Ok::<_, Box<dyn std::error::Error>>(shown.1)
            };
            let (item, pages) = (part("proficiency.item")?, part("proficiency.pages")?);
            let near = |found: bevy::math::Vec2, wanted: [f32; 2]| {
                (found * scale - bevy::math::Vec2::from_array(wanted))
                    .abs()
                    .max_element()
                    <= 1.
            };
            assert!(near(pages.size(), [202., 25.]), "{pages:?}");
            assert!(near(pages.min - item.min, [0., 163.]), "{item:?} {pages:?}");
            tap(&mut played, Kind::Page(Page::Shaping))?;
            tap(&mut played, Kind::Slot(2))?;
            second(&mut played, 30, &["Empty"])?;

            tap(&mut played, Kind::Modify(1))?;
            changed(&mut played, 30, ModificationOperation::Modify { level: 1 })?;
            let shaped = ["Shapes level 2", "Rank 0 of 10", "Now: Life leech 2%"];
            second(&mut played, 31, &shaped)?;
            // Without an orb its button is off.
            played.wait("the orb button is off", |app| {
                let orb = super::press::control(app, |kind| kind == Kind::Shape(Intent::OrbRank));
                orb.is_some_and(|orb| {
                    let world = app.world();
                    world.get::<bevy::ui::InteractionDisabled>(orb).is_some()
                })
            })?;
            tap(&mut played, Kind::Shape(Intent::RankUp))?;
            changed(&mut played, 31, ModificationOperation::RankUp)?;
            second(&mut played, 32, &["Rank 1 of 10"])?;

            // When the server finds no orb the rank stays; the next try has one.
            tap(&mut played, Kind::Shape(Intent::OrbRank))?;
            changed(&mut played, 32, ModificationOperation::OrbRank)?;
            played.reads("You do not have an orb.")?;
            second(&mut played, 32, &["Rank 1 of 10"])?;
            tap(&mut played, Kind::Shape(Intent::OrbRank))?;
            changed(&mut played, 32, ModificationOperation::OrbRank)?;
            second(&mut played, 33, &["Rank 2 of 10"])?;

            tap(&mut played, Kind::Shape(Intent::ReshapeOffer))?;
            changed(&mut played, 33, ModificationOperation::ReshapeOffer)?;
            second(&mut played, 34, &["Now: Life leech 2%", "Critical 4%"])?;
            tap(&mut played, Kind::Offer(2))?;
            played.wait("the chosen offer", |app| {
                let panel = app.world().resource::<Window>().snapshot.as_ref();
                panel.is_some_and(|panel| panel.shaping_choice == 2)
            })?;
            quiet(&played);
            tap(&mut played, Kind::Shape(Intent::ReshapeChoose))?;
            let choice = ModificationOperation::ReshapeChoose { choice: Some(2) };
            changed(&mut played, 34, choice)?;
            second(&mut played, 35, &["Rank 2 of 10", "Now: Critical 4%"])?;

            // Clear asks first and No keeps the slot.
            tap(&mut played, Kind::Shape(Intent::Clear))?;
            played.reads("Do you want to clear slot 2? This costs 15 dust.")?;
            played.press("No")?;
            second(&mut played, 35, &["Rank 2 of 10"])?;
            quiet(&played);
            tap(&mut played, Kind::Shape(Intent::Clear))?;
            played.press("Yes")?;
            changed(&mut played, 35, ModificationOperation::Clear)?;
            second(&mut played, 36, &["Empty"])?;
            quiet(&played);
        }
        Ok(())
    })
}
