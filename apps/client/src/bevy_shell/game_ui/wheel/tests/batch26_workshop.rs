//! The third gem reshaped, its new modifier upgraded, and the gem put in a vessel and taken out
//! again with the player's mouse. Each click on a priced button pays once.
use super::super::{Kind, State, parts::Cell};
use super::batch16_clicks::control;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
use bevy::prelude::*;
use oteryn_client_runtime::{
    gem_presentation::{COMMAND_TYPE_GEM_PRESENTATION, Effect, Modifier, Reply, Request},
    wheel_allocation::{
        atelier::{
            GradeQuote, GradeView,
            v2::{
                AtelierReply, COMMAND_TYPE_ATELIER_V2_MUTATE, COMMAND_TYPE_ATELIER_V2_QUERY,
                COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL, COMMAND_TYPE_ATELIER_V2_RESHAPE,
                COMMAND_TYPE_ATELIER_V2_SET_LOCK, GemView, Mutation, VesselSlotView, decode_mutate,
                decode_replace_vessel, decode_reshape, encode_reply,
            },
        },
        wheel::{COMMAND_TYPE_WHEEL_ALLOCATION, WheelAllocationReply, encode_wheel_reply},
    },
};

/// The third of the character's gems.
const GEM: [u8; 16] = [0x0C; 16];
const REFUSED: &str =
    "The server refused the change; check Premium, points, location and resources";
/// Kind, id and name of each modifier; the server draws the last one.
const MODIFIERS: [(u8, u16, &str); 4] = [
    (0, 0, "Bonus Health"),
    (0, 31, "Capacity"),
    (1, 5, "Gift of Life"),
    (1, 7, "Divine Empowerment"),
];
/// The qualities of the server's first eight vessels; the other four stay closed.
const VESSELS: [u8; 12] = [0, 1, 2, 0, 2, 1, 2, 2, 0, 0, 0, 0];

struct Board {
    revision: u64,
    wheel: u64,
    gems: Vec<GemView>,
    grade: u8,
    refusals: u8,
}

impl Board {
    /// The replies of the item dispatch's gameplay_transport/atelier/v2.rs (`encode_board`),
    /// wheel_allocation and gem_presentation handlers. The Wheel preview is refused.
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        match kind {
            COMMAND_TYPE_WHEEL_ALLOCATION => encode_wheel_reply(&WheelAllocationReply {
                refused: false,
                revision: self.wheel,
                points: [0; 36],
                vessels: None,
            })
            .map(Answer::accept)
            .map_err(fault),
            COMMAND_TYPE_ATELIER_V2_QUERY => self.board(false, true),
            COMMAND_TYPE_ATELIER_V2_RESHAPE => {
                let request = decode_reshape(payload).map_err(fault)?;
                for gem in self.gems.iter_mut().filter(|gem| gem.id == request.gem) {
                    if let Some(modifier) = gem.modifiers.get_mut(usize::from(request.position) - 1)
                    {
                        *modifier = 7;
                    }
                }
                self.revision += 1;
                self.board(false, false)
            }
            COMMAND_TYPE_ATELIER_V2_MUTATE if self.refusals > 0 => {
                self.refusals -= 1;
                self.board(true, false)
            }
            COMMAND_TYPE_ATELIER_V2_MUTATE => {
                self.grade += 1;
                self.revision += 1;
                self.board(false, false)
            }
            COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL => {
                let request = decode_replace_vessel(payload).map_err(fault)?;
                for gem in &mut self.gems {
                    if gem.slot == Some(request.slot) {
                        gem.slot = None;
                    }
                    if request.gem == Some(gem.id) {
                        gem.slot = Some(request.slot);
                    }
                }
                self.wheel += 1;
                self.board(false, false)
            }
            COMMAND_TYPE_ATELIER_V2_SET_LOCK => {
                for gem in self.gems.iter_mut().filter(|gem| gem.id == GEM) {
                    gem.locked = true;
                }
                self.revision += 1;
                self.board(false, false)
            }
            COMMAND_TYPE_GEM_PRESENTATION => {
                let request = Request::decode(payload).ok_or("a malformed gem query")?;
                Reply {
                    request,
                    catalogue: "current".into(),
                    vocation: "knight".into(),
                    modifiers: MODIFIERS
                        .iter()
                        .map(|(kind, id, name)| Modifier {
                            kind: *kind,
                            id: *id,
                            name: (*name).into(),
                            effects: vec![Effect {
                                name: "Bonus".into(),
                                target: String::new(),
                                unit: 1,
                                values: [1000, 1100, 1200, 1500],
                            }],
                        })
                        .collect(),
                    grades_current: true,
                    qualified_gems: self.gems.iter().map(|gem| gem.id).collect(),
                }
                .encode()
                .map(Answer::accept)
                .ok_or_else(|| "the gem values do not encode".into())
            }
            _ => Ok(Answer::reject(Vec::new())),
        }
    }

    /// Prices come only with the query, as in the server's projection.
    fn board(&self, refused: bool, query: bool) -> Result<Answer, String> {
        let quotes = (0..2).flat_map(|kind| {
            (1..=3).map(move |grade| GradeQuote {
                kind,
                grade,
                gold: 2_000_000 * u64::from(grade) + u64::from(kind),
                fragments: 5 * u32::from(grade),
            })
        });
        encode_reply(&AtelierReply {
            refused,
            revision: self.revision,
            wheel_revision: self.wheel,
            in_temple: true,
            premium: true,
            gems: self.gems.clone(),
            grades: vec![GradeView {
                kind: 1,
                mod_id: 7,
                grade: self.grade,
            }],
            quality_quotes: Vec::new(),
            grade_quotes: quotes.filter(|_| query).collect(),
            vessels: (0..)
                .zip(VESSELS)
                .map(|(slot, quality)| VesselSlotView {
                    quality,
                    open: slot < 5,
                    gem: self
                        .gems
                        .iter()
                        .find(|gem| gem.slot == Some(slot))
                        .map(|gem| gem.id),
                })
                .collect(),
            vessel_nodes: Vec::new(),
            vessel_node_bonus: 1,
            resistance_capped: false,
        })
        .map(Answer::accept)
        .map_err(fault)
    }
}

/// The client with three gems, twelve vessels and the prices of the workshop.
pub(super) fn three_gems(size: [u32; 2]) -> TestResult<Played> {
    let mut board = Board {
        revision: 3,
        wheel: 20,
        gems: vec![
            gem(0x0A, &[31]),
            gem(0x0B, &[31, 0]),
            gem(0x0C, &[31, 0, 5]),
        ],
        grade: 0,
        refusals: 0,
    };
    Played::new(size, &[6, 148, 483], &[], move |kind, payload| {
        board.answer(kind, payload)
    })
}

fn gem(id: u8, modifiers: &[u16]) -> GemView {
    GemView {
        id: [id; 16],
        quality: u8::try_from(modifiers.len() - 1).unwrap_or(0),
        locked: false,
        slot: None,
        modifiers: modifiers.to_vec(),
    }
}

/// Waits until this control is there and no command is on its way.
fn ready(played: &mut Played, what: &str, kind: &Kind) -> TestResult {
    played.wait(what, |app| {
        control(app, kind).is_some()
            && app
                .world()
                .resource::<State>()
                .seen
                .as_ref()
                .is_some_and(|panel| {
                    panel.ready() && panel.gems.pending.is_none() && panel.diagram.pending.is_none()
                })
    })
}

fn shows(played: &mut Played, part: &str) -> TestResult {
    played.texts(part, |texts| texts.iter().any(|text| text.contains(part)))
}

/// Clicks this button twice at one place, as an impatient player does.
fn press_twice(played: &mut Played, caption: &str) -> TestResult {
    let find = |app: &mut App| button_captioned(app, caption);
    played.client.option_reach(caption, find)?;
    let (_, place) = played.client.shown(caption, find)?;
    played.client.player_click_at(place.center())?;
    played.client.player_click_at(place.center())
}

/// The next vessel change must be this one.
fn vessel_sent(played: &mut Played, wheel: u64, gem: Option<[u8; 16]>) -> TestResult {
    let request = decode_replace_vessel(&played.sent(COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL)?)
        .map_err(fault)?;
    assert_eq!(
        (request.expected_wheel_revision, request.slot, request.gem),
        (wheel, 4, gem)
    );
    Ok(())
}

#[test]
fn the_third_gem_is_reshaped_upgraded_and_moved_once_per_click() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut board = Board {
                revision: 3,
                wheel: 20,
                gems: vec![
                    gem(0x0A, &[31]),
                    gem(0x0B, &[31, 0]),
                    gem(0x0C, &[31, 0, 5]),
                ],
                grade: 0,
                refusals: 1,
            };
            let mut played = Played::new(size, &[6, 148, 483], &[], move |kind, payload| {
                board.answer(kind, payload)
            })?;
            played.open("wheel")?;
            shows(
                &mut played,
                "Wheel preview unavailable for the current scope or state.",
            )?;
            played.press("Gem Atelier")?;
            played.client.click("the third gem", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &Cell)>()
                    .iter(world)
                    .find_map(|(entity, cell)| (cell.index() == Some(2)).then_some(entity))
            })?;
            ready(&mut played, "the third gem", &Kind::Destroy(GEM))?;
            shows(&mut played, "Gift of Life (I)")?;

            // Position 3 costs 5,000,000 gold and three greater fragments (Winter Update 2026).
            let reshape = |played: &mut Played| {
                let kind = Kind::Reshape(GEM, (1, 5));
                played
                    .client
                    .option_press("Reshape the third mod", |app| control(app, &kind))
            };
            let question = concat!(
                "Do you want to reshape the mod 'Gift of Life' for 5,000,000 gold ",
                "and 3 greater fragments?"
            );
            reshape(&mut played)?;
            shows(&mut played, question)?;
            played.press("No")?;
            played.texts("the closed question", |texts| {
                !texts.iter().any(|text| text == question)
            })?;
            shows(&mut played, "Gift of Life (I)")?;
            assert!(played.unread(COMMAND_TYPE_ATELIER_V2_RESHAPE).is_empty());
            reshape(&mut played)?;
            shows(&mut played, question)?;
            press_twice(&mut played, "Yes")?;
            let request =
                decode_reshape(&played.sent(COMMAND_TYPE_ATELIER_V2_RESHAPE)?).map_err(fault)?;
            assert_eq!(
                (request.expected_revision, request.gem, request.position),
                (3, GEM, 3)
            );
            shows(&mut played, "Divine Empowerment (I)")?;

            // The mod leads to the workshop, where the button beside the price pays it. The
            // refused upgrade changes nothing and can be paid again.
            played.press("Divine Empowerment (I)")?;
            for grade in [1, 2] {
                ready(&mut played, "the next grade", &Kind::Enhance((1, 7), 1))?;
                shows(&mut played, "2,000,001")?;
                played.texts("the fragments", |texts| {
                    texts.iter().any(|text| text == "5")
                })?;
                played.press("Enhance")?;
                let request =
                    decode_mutate(&played.sent(COMMAND_TYPE_ATELIER_V2_MUTATE)?).map_err(fault)?;
                assert_eq!(
                    (request.expected_revision, request.mutation),
                    (4, Mutation::GradeUp { kind: 1, mod_id: 7 })
                );
                if grade == 1 {
                    shows(&mut played, REFUSED)?;
                }
                ready(
                    &mut played,
                    "the grade after the answer",
                    &Kind::Enhance((1, 7), grade),
                )?;
            }

            // The fourth vessel takes only a lesser gem; the fifth one takes this gem.
            played.press("Gem Atelier")?;
            let vessel = |played: &mut Played, slot: u8| {
                played
                    .client
                    .click("the vessel", |app| control(app, &Kind::Vessel(slot)))
            };
            vessel(&mut played, 3)?;
            ready(&mut played, "a lesser gem", &Kind::Place([0x0A; 16], 3))?;
            vessel(&mut played, 4)?;
            ready(&mut played, "the greater gem", &Kind::Place(GEM, 4))?;
            played.press("Place in Vessel")?;
            vessel_sent(&mut played, 20, Some(GEM))?;
            shows(&mut played, "In vessel 5")?;
            ready(&mut played, "the held gem", &Kind::Remove(4))?;
            played.press("Remove from Vessel")?;
            vessel_sent(&mut played, 21, None)?;
            ready(&mut played, "the free gem", &Kind::Place(GEM, 4))?;

            // Commands go in order, so a second one of a double click precedes this lock.
            played
                .client
                .click("the lock", |app| control(app, &Kind::Lock(GEM, true)))?;
            played.sent(COMMAND_TYPE_ATELIER_V2_SET_LOCK)?;
            for kind in [
                COMMAND_TYPE_ATELIER_V2_RESHAPE,
                COMMAND_TYPE_ATELIER_V2_MUTATE,
                COMMAND_TYPE_ATELIER_V2_REPLACE_VESSEL,
            ] {
                let more = played.unread(kind);
                assert!(more.is_empty(), "command {kind} sent twice: {more:?}");
            }
        }
        Ok(())
    })
}
