//! Gems revealed, locked and destroyed with the player's mouse, from the Wheel button to the
//! server's answers.
use super::super::{Kind, State, parts::Cell};
use super::batch16_clicks::control;
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, player_keys::button_captioned, scenario},
    game_ui::live_client_tests::{
        batch17_script::{Answer, Played, fault},
        batch23_answers::toolbar,
    },
};
use bevy::{prelude::*, ui::InteractionDisabled};
use oteryn_client_runtime::{
    gem_presentation::{COMMAND_TYPE_GEM_PRESENTATION, Effect, Modifier, Reply, Request},
    wheel_allocation::{
        atelier::{
            AtelierReply, COMMAND_TYPE_ATELIER_MUTATE, COMMAND_TYPE_ATELIER_QUERY,
            COMMAND_TYPE_ATELIER_SET_LOCK, GemView, Mutation, QualityQuote, decode_mutate,
            decode_set_lock, encode_reply,
        },
        wheel::{COMMAND_TYPE_WHEEL_ALLOCATION, WheelAllocationReply, encode_wheel_reply},
    },
};

const KEPT: [u8; 16] = [0x0A; 16];
const FOUND: [u8; 16] = [0x0B; 16];
const REFUSED: &str =
    "The server refused the change; check Premium, points, location and resources";

/// The gems of the character and the refusals the server still has to give.
struct Board {
    revision: u64,
    gems: Vec<GemView>,
    refusals: u8,
}

impl Board {
    /// The replies of the item dispatch's gameplay_transport/atelier.rs (`project_atelier_board`),
    /// wheel_allocation and gem_presentation handlers. The Wheel preview is refused.
    fn answer(&mut self, kind: u32, payload: &[u8]) -> Result<Answer, String> {
        match kind {
            COMMAND_TYPE_WHEEL_ALLOCATION => encode_wheel_reply(&WheelAllocationReply {
                refused: false,
                revision: 2,
                points: [0; 36],
                vessels: None,
            })
            .map(Answer::accept)
            .map_err(fault),
            COMMAND_TYPE_ATELIER_QUERY => self.board(false, true),
            COMMAND_TYPE_ATELIER_SET_LOCK => {
                let request = decode_set_lock(payload).map_err(fault)?;
                for gem in &mut self.gems {
                    if gem.id == request.gem {
                        gem.locked = request.locked;
                    }
                }
                self.revision += 1;
                self.board(false, false)
            }
            COMMAND_TYPE_ATELIER_MUTATE => {
                match decode_mutate(payload).map_err(fault)?.mutation {
                    Mutation::Reveal { quality } => self.gems.push(gem(FOUND, quality)),
                    Mutation::Dismantle { .. } if self.refusals > 0 => {
                        self.refusals -= 1;
                        return self.board(true, false);
                    }
                    Mutation::Dismantle { gem } => self.gems.retain(|held| held.id != gem),
                    other => return Err(fault(other)),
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
                    modifiers: vec![Modifier {
                        kind: 0,
                        id: 48,
                        name: "Capacity".into(),
                        effects: vec![Effect {
                            name: "Capacity".into(),
                            target: String::new(),
                            unit: 1,
                            values: [500_000, 550_000, 600_000, 750_000],
                        }],
                    }],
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
        let prices = [(125_000, 1, 5), (1_000_000, 2, 10)];
        let quotes = (0..)
            .zip(prices)
            .map(|(quality, (reveal_gold, min, max))| QualityQuote {
                quality,
                reveal_gold,
                switch_gold: 125_000,
                fragment_kind: 0,
                fragment_min: min,
                fragment_max: max,
            });
        encode_reply(&AtelierReply {
            refused,
            revision: self.revision,
            gems: self.gems.clone(),
            grades: Vec::new(),
            quality_quotes: quotes.filter(|_| query).collect(),
            grade_quotes: Vec::new(),
        })
        .map(Answer::accept)
        .map_err(fault)
    }
}

fn gem(id: [u8; 16], quality: u8) -> GemView {
    GemView {
        id,
        quality,
        domain: 0,
        locked: false,
        vessel: false,
        modifiers: vec![48; usize::from(quality) + 1],
    }
}

/// Waits until the Atelier has chosen this gem and no command is on its way.
fn chosen(played: &mut Played, gem: [u8; 16]) -> TestResult {
    played.wait("the chosen gem", |app| {
        control(app, &Kind::Destroy(gem)).is_some()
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

/// Clicks the gem in this cell of the grid.
fn pick(played: &mut Played, index: usize) -> TestResult {
    played.client.click("the gem in the grid", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &Cell)>()
            .iter(world)
            .find_map(|(entity, cell)| (cell.index() == Some(index)).then_some(entity))
    })
}

/// Whether the button of the chosen gem takes a click.
fn enabled(played: &mut Played, kind: &Kind) -> bool {
    let app = &mut played.client.app;
    control(app, kind)
        .is_some_and(|button| app.world().get::<InteractionDisabled>(button).is_none())
}

/// Waits for this part of a text.
fn shows(played: &mut Played, part: &str) -> TestResult {
    played.texts(part, |texts| texts.iter().any(|text| text.contains(part)))
}

/// The next Atelier change must be this one, on this revision, and the only one.
fn mutated(played: &mut Played, revision: u64, mutation: &Mutation) -> TestResult {
    let request = decode_mutate(&played.sent(COMMAND_TYPE_ATELIER_MUTATE)?).map_err(fault)?;
    assert_eq!(
        (request.expected_revision, &request.mutation),
        (revision, mutation)
    );
    assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());
    Ok(())
}

fn lock_sent(played: &mut Played, revision: u64, locked: bool) -> TestResult {
    let request = decode_set_lock(&played.sent(COMMAND_TYPE_ATELIER_SET_LOCK)?).map_err(fault)?;
    assert_eq!(
        (request.expected_revision, request.gem, request.locked),
        (revision, FOUND, locked)
    );
    Ok(())
}

#[test]
fn a_gem_is_revealed_and_destroyed_only_after_it_is_unlocked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut board = Board {
                revision: 3,
                gems: vec![gem(KEPT, 0)],
                refusals: 1,
            };
            let mut played = Played::new(size, &[6, 148], &[], move |kind, payload| {
                board.answer(kind, payload)
            })?;
            let destroy = Mutation::Dismantle { gem: FOUND };
            played.open("wheel")?;
            shows(
                &mut played,
                "Wheel preview unavailable for the current scope or state.",
            )?;
            played.press("Gem Atelier")?;
            chosen(&mut played, KEPT)?;

            // The price stands beside the button, so the click pays it.
            shows(&mut played, "1,000k")?;
            played
                .client
                .click("Reveal a regular gem", |app| control(app, &Kind::Reveal(1)))?;
            mutated(&mut played, 3, &Mutation::Reveal { quality: 1 })?;
            played.wait("the revealed gem", |app| {
                control(app, &Kind::Lock(FOUND, true)).is_some()
            })?;
            chosen(&mut played, KEPT)?;
            pick(&mut played, 1)?;
            chosen(&mut played, FOUND)?;
            shows(&mut played, "Guardian Gem")?;

            // A locked gem cannot be destroyed, as in the reference's gematelier.lua.
            let lock = |played: &mut Played, locked: bool| {
                played.client.click("the lock of the gem", |app| {
                    control(app, &Kind::Lock(FOUND, locked))
                })
            };
            lock(&mut played, true)?;
            lock_sent(&mut played, 4, true)?;
            played.wait("the locked gem", |app| {
                control(app, &Kind::Lock(FOUND, false)).is_some()
            })?;
            chosen(&mut played, FOUND)?;
            assert!(!enabled(&mut played, &Kind::Destroy(FOUND)));
            played.press_at("Dismantle")?;
            played.client.app.update();
            assert!(button_captioned(&mut played.client.app, "Yes").is_none());
            lock(&mut played, false)?;
            lock_sent(&mut played, 5, false)?;
            played.wait("the unlocked gem", |app| {
                control(app, &Kind::Lock(FOUND, true)).is_some()
            })?;
            chosen(&mut played, FOUND)?;

            let question = "Are you sure you want to destroy this gem?";
            played.press("Dismantle")?;
            shows(&mut played, question)?;
            played.press("No")?;
            played.texts("the closed question", |texts| {
                !texts.iter().any(|text| text == question)
            })?;
            assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());
            chosen(&mut played, FOUND)?;

            played.press("Dismantle")?;
            played.press("Yes")?;
            mutated(&mut played, 6, &destroy)?;
            shows(&mut played, REFUSED)?;
            chosen(&mut played, FOUND)?;

            played.press("Dismantle")?;
            played.press("Yes")?;
            mutated(&mut played, 6, &destroy)?;
            chosen(&mut played, KEPT)?;
            played.texts("only the kept gem", |texts| {
                texts.iter().any(|text| text == "Lesser Guardian Gem")
                    && !texts.iter().any(|text| text == "Guardian Gem")
            })?;
        }
        Ok(())
    })
}

/// The question covers the toolbar, so the Wheel cannot close under it; the answer frees both.
#[test]
fn the_gem_question_holds_the_wheel_open_until_its_answer() -> TestResult {
    scenario(|| {
        let mut board = Board {
            revision: 3,
            gems: vec![gem(KEPT, 0)],
            refusals: 0,
        };
        let mut played = Played::new(SIZES[1], &[6, 148], &[], move |kind, payload| {
            board.answer(kind, payload)
        })?;
        played.open("wheel")?;
        shows(
            &mut played,
            "Wheel preview unavailable for the current scope or state.",
        )?;
        played.press("Gem Atelier")?;
        chosen(&mut played, KEPT)?;
        played.press("Dismantle")?;
        let question = "Are you sure you want to destroy this gem?";
        shows(&mut played, question)?;
        assert!(played.client.link()?.wheel_panel().gems.review.is_some());

        let (_, place) = played
            .client
            .shown("the Wheel button", |app| toolbar(app, "wheel"))?;
        played.client.player_click_at(place.center())?;
        shows(&mut played, question)?;
        assert!(played.client.link()?.wheel_panel().open);

        played.press("No")?;
        played.wait("the end of the question", |app| {
            button_captioned(app, "No").is_none()
        })?;
        assert!(played.client.link()?.wheel_panel().gems.review.is_none());
        played.open("wheel")?;
        played.texts("the closed Atelier", |texts| {
            !texts.iter().any(|text| text == "Gem Atelier")
        })?;
        assert!(!played.client.link()?.wheel_panel().open);
        assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());
        Ok(())
    })
}
