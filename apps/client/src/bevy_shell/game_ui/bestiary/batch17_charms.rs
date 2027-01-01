//! A charm unlocked and assigned to the chosen creature with the player's mouse, from the
//! Cyclopedia button to the server's answers.
use super::super::{Control, Kind};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::{
        cyclopedia_navigation::{Destination, Subject, SubjectButton},
        live_client_tests::batch17_script::{Answer, Played, fault},
    },
};
use bevy::prelude::*;
use oteryn_client_runtime::charm_progression::{
    COMMAND_TYPE_CHARM_PROGRESSION, CharmProgressionAction as Action,
    CharmProgressionOutcome as Outcome, CharmProgressionReply,
    bestiary::BestiaryRaceProgress,
    catalogue::{Card, Page, decode_charm_request, decode_request, encode_page},
    charm::{CharmAssignDisposition, CharmKind, CharmState, CharmUnlockDisposition, CharmView},
    decode_charm_progression_request, encode_charm_progression_reply,
};
use std::num::NonZeroU32;

const WOUND: NonZeroU32 = NonZeroU32::MIN;
const DODGE: NonZeroU32 = WOUND.saturating_add(1);
const TROLL: NonZeroU32 = NonZeroU32::MIN.saturating_add(14);
const RAT: NonZeroU32 = NonZeroU32::MIN.saturating_add(20);
/// The price of each stage of Dodge as this server asks it; the last stage has no next one.
const PRICES: [u32; 4] = [240, 480, 960, 0];

fn card(id: NonZeroU32, name: &str, category: &str, look: u32) -> Result<Card, String> {
    Ok(Card {
        race: u16::try_from(id.get()).map_err(fault)?,
        name: name.into(),
        category: category.into(),
        outfit_look_type: look,
        ..Card::default()
    })
}

/// The charms of the character: Dodge can change, Wound stays locked.
struct Book {
    stage: u8,
    race: Option<NonZeroU32>,
    points: u32,
}

impl Book {
    /// The replies of the progression dispatch's gameplay_transport/charm_progression.rs.
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        if kind != COMMAND_TYPE_CHARM_PROGRESSION {
            return Ok(Answer::reject(Vec::new()));
        }
        let page = match payload.first() {
            Some(255) => {
                let race = decode_request(payload).map_err(fault)?.race;
                let creatures = [
                    card(TROLL, "Troll", "Humanoid", 15)?,
                    card(RAT, "Rat", "Mammal", 21)?,
                ];
                Page {
                    next: None,
                    categories: vec!["Humanoid".into(), "Mammal".into()],
                    cards: creatures
                        .into_iter()
                        .filter(|card| race == 0 || card.race == race)
                        .collect(),
                }
            }
            Some(254) if decode_charm_request(payload).map_err(fault)? == 0 => Page {
                next: None,
                categories: vec!["Major".into()],
                cards: vec![
                    card(WOUND, "Wound", "Major", 0)?,
                    card(DODGE, "Dodge", "Major", 0)?,
                ],
            },
            _ => {
                let action = decode_charm_progression_request(payload).map_err(fault)?;
                return self.act(&action).map(Answer::accept);
            }
        };
        encode_page(&page).map(Answer::accept).map_err(fault)
    }

    fn act(&mut self, action: &Action) -> Result<Vec<u8>, String> {
        let outcome = match action {
            Action::Query => Outcome::Query,
            Action::Unlock {
                charm,
                expected_stage,
            } if *charm == DODGE && *expected_stage == self.stage => {
                self.points -= PRICES[usize::from(self.stage)];
                self.stage += 1;
                Outcome::Unlock(CharmUnlockDisposition::Unlocked)
            }
            Action::Assign { charm, .. } if *charm != DODGE || self.stage == 0 => {
                Outcome::Assign(CharmAssignDisposition::CharmLocked)
            }
            Action::Assign { race, .. } => {
                self.race = Some(*race);
                Outcome::Assign(CharmAssignDisposition::Assigned)
            }
            other => return Err(fault(other)),
        };
        let charm = |charm, unlocked_stage, assigned_race, next_stage_cost| CharmState {
            charm,
            kind: CharmKind::Major,
            unlocked_stage,
            assigned_race,
            next_stage_cost,
            effect_active: true,
        };
        encode_charm_progression_reply(&CharmProgressionReply {
            totals: None,
            outcome,
            fee_gold: 0,
            bestiary: [TROLL, RAT]
                .map(|race| BestiaryRaceProgress {
                    race,
                    kill_count: 30,
                    kill_thresholds: [10, 20, 30],
                })
                .into(),
            charms: CharmView {
                charms: vec![
                    charm(WOUND, 0, None, 150),
                    charm(
                        DODGE,
                        self.stage,
                        self.race,
                        PRICES[usize::from(self.stage)],
                    ),
                ],
                charm_points_available: self.points,
                minor_charm_echoes_available: 0,
                assignment_slot_limit: Some(DODGE),
            },
        })
        .map_err(fault)
    }
}

/// Clicks a subject of the Cyclopedia's own bar.
fn go(played: &mut Played, from: Subject, to: Subject, name: &str) -> TestResult {
    played.client.click(name, |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &SubjectButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                (button.from == from && button.to == Destination::Open(to)).then_some(entity)
            })
    })
}

/// The charm actions sent so far, without the questions that load the window.
fn actions(played: &Played) -> Vec<Action> {
    played
        .unread(COMMAND_TYPE_CHARM_PROGRESSION)
        .iter()
        .filter_map(|payload| decode_charm_progression_request(payload).ok())
        .filter(|action| *action != Action::Query)
        .collect()
}

/// Waits until the list shows the chosen charm in this state.
fn dodge(played: &mut Played, state: &str) -> TestResult {
    let caption = format!("> Dodge (Major) — {state}");
    played.texts(&caption, |texts| texts.contains(&caption))
}

#[test]
fn a_charm_is_unlocked_at_its_price_and_assigned_to_the_chosen_creature() -> TestResult {
    let assign = Action::Assign {
        charm: DODGE,
        race: RAT,
    };
    let unlock = Action::Unlock {
        charm: DODGE,
        expected_stage: 0,
    };
    scenario(move || {
        for size in SIZES {
            let mut book = Book {
                stage: 0,
                race: None,
                points: 500,
            };
            let mut played = Played::new(size, &[6, 67, 199], &[], move |kind, payload| {
                book.answer(kind, payload)
            })?;
            played.open("cyclopedia")?;
            go(
                &mut played,
                Subject::Character,
                Subject::Bestiary,
                "Bestiary",
            )?;
            let rat = Kind::Select(u16::try_from(RAT.get())?);
            played.client.option_press("the tile of the rat", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Control)>()
                    .iter(world)
                    .find_map(|(entity, control)| (control.kind == rat).then_some(entity))
            })?;
            played.reads("> Rat")?;
            go(&mut played, Subject::Bestiary, Subject::Charms, "Charms")?;
            played.reads("Selected creature: Rat")?;
            played.press("Dodge (Major) — stage 0/3, next cost 240, unassigned")?;
            dodge(&mut played, "stage 0/3, next cost 240, unassigned")?;

            // The server refuses a locked charm.
            played.press("Assign to selected creature")?;
            played.reads("Assign Dodge to Rat?")?;
            assert!(actions(&played).is_empty(), "sent before Confirm");
            played.press("Confirm")?;
            played.reads("Unlock this charm before assigning it.")?;
            assert_eq!(actions(&played), [assign]);
            dodge(&mut played, "stage 0/3, next cost 240, unassigned")?;

            played.press("Unlock next stage")?;
            played.reads("Unlock Dodge for 240 charm points?")?;
            played.press("Cancel")?;
            played.press("Unlock next stage")?;
            assert_eq!(actions(&played), [assign]);
            played.press("Confirm")?;
            played.reads("Charm unlocked.")?;
            assert_eq!(actions(&played), [assign, unlock]);
            played.reads("Charms — points: 260 ")?;
            dodge(&mut played, "stage 1/3, next cost 480, unassigned")?;

            played.press("Assign to selected creature")?;
            played.press("Confirm")?;
            played.reads("Charm assigned.")?;
            assert_eq!(actions(&played), [assign, unlock, assign]);
            dodge(&mut played, "stage 1/3, next cost 480, Rat")?;
        }
        Ok(())
    })
}
