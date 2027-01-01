//! A charm unlocked and assigned to the chosen creature with the player's mouse, from the
//! Cyclopedia button to the server's answers.
use super::super::{Act, Question, TargetSearch};
use super::{control, line};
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

/// The text of Dodge as `charm_details.rs` of the server writes it.
const DETAIL: &str = "Avoid the creature's attack.\r\n\
    Stage 1: Trigger chance 5.00%; cost 240 Charm Points\r\n\
    Stage 2: Trigger chance 10.00%; cost 480 Charm Points\r\n\
    Stage 3: Trigger chance 11.50%; cost 960 Charm Points";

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
    /// Refuses the next unlock.
    refuse: bool,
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
                    Card {
                        detail: DETAIL.into(),
                        ..card(DODGE, "Dodge", "Major", 0)?
                    },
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
                if std::mem::take(&mut self.refuse) {
                    return self.reply(Outcome::Unlock(CharmUnlockDisposition::Rejected));
                }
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
        self.reply(outcome)
    }

    fn reply(&self, outcome: Outcome) -> Result<Vec<u8>, String> {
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

fn press(played: &mut Played, act: &Act) -> TestResult {
    let what = format!("{act:?}");
    played.client.option_press(&what, |app| control(app, act))
}

/// The row of the open creature list that shows this name.
pub(super) fn row(app: &mut App, name: &str) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(&Text, &ChildOf)>()
        .iter(world)
        .filter(|(text, _)| text.0 == name)
        .map(|(_, parent)| parent.parent())
        .find(|parent| {
            world
                .get::<crate::bevy_shell::game_ui::parts::Cell>(*parent)
                .is_some()
        })
}

fn locked(app: &mut App) -> usize {
    let world = app.world_mut();
    world
        .query::<&super::super::charm_page::LockedCharm>()
        .iter(world)
        .count()
}

#[test]
fn the_value_of_a_charm_stage_is_read_from_its_text() {
    use super::super::model::stage_value;
    assert_eq!(stage_value(DETAIL, 1).as_deref(), Some("5%"));
    assert_eq!(stage_value(DETAIL, 3).as_deref(), Some("11.5%"));
    assert_eq!(stage_value(DETAIL, 4), None);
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
                refuse: true,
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
            go(&mut played, Subject::Bestiary, Subject::Charms, "Charms")?;
            press(&mut played, &Act::Charm(DODGE.get()))?;
            played.wait("the price of Dodge", |app| line(app, "240"))?;

            // Nothing is sent before Yes, and nothing at all after No.
            let question =
                "Do you want to unlock the Charm Dodge? This will cost you 240 Charm Points?";
            press(&mut played, &Act::Ask(Question::Unlock))?;
            played.reads(question)?;
            played.press("No")?;
            played.wait("the closed question", |app| !line(app, question))?;
            assert!(actions(&played).is_empty(), "sent before Yes");

            // The server refuses once; the charm and the points stay.
            press(&mut played, &Act::Ask(Question::Unlock))?;
            played.press("Yes")?;
            played.reads("The server refused to unlock this charm.")?;
            assert_eq!(actions(&played), [unlock]);
            played.wait("the same price and points", |app| {
                line(app, "240") && line(app, "500")
            })?;

            press(&mut played, &Act::Ask(Question::Unlock))?;
            played.press("Yes")?;
            played.reads("Charm unlocked.")?;
            assert_eq!(actions(&played), [unlock, unlock]);
            played.wait("the next price", |app| {
                line(app, "480") && line(app, "260") && line(app, "Upgrade to 10%")
            })?;
            // Only Wound is still under the dots.
            played.wait("one locked charm", |app| locked(app) == 1)?;

            // The finished creatures stand beside the charm; typing narrows them.
            played.wait("both creatures", |app| {
                row(app, "Rat").is_some() && row(app, "Troll").is_some()
            })?;
            played.client.option_type(
                "the creature search",
                |app| {
                    let world = app.world_mut();
                    world
                        .query_filtered::<Entity, With<TargetSearch>>()
                        .iter(world)
                        .next()
                },
                "ra",
            )?;
            played.wait("only the rat", |app| {
                row(app, "Rat").is_some() && row(app, "Troll").is_none()
            })?;
            played.client.click("the rat", |app| row(app, "Rat"))?;
            press(&mut played, &Act::Ask(Question::Assign))?;
            played.reads("Do you want to use the Charm Dodge for this creature?")?;
            assert_eq!(actions(&played), [unlock, unlock]);
            played.press("Yes")?;
            played.reads("Charm assigned.")?;
            assert_eq!(actions(&played), [unlock, unlock, assign]);
        }
        Ok(())
    })
}
