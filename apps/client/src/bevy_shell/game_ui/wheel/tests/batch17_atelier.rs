//! A gem revealed, locked and destroyed with the player's mouse, from the Wheel button to the
//! server's answers.
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::batch17_script::{Answer, Played, fault},
};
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

/// Waits until the Atelier shows this gem as the chosen one, with the server's current values.
fn chosen(played: &mut Played, label: &str) -> TestResult {
    let heading = format!("\n\n{label}\n");
    played.texts(label, |texts| {
        texts
            .iter()
            .any(|text| text.contains(&heading) && text.contains("Server values for knight"))
    })
}

/// Waits for this part of a text. The Wheel behind the Atelier repeats some of them.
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
            played.press("Gem Atelier / Workshop")?;
            chosen(&mut played, "Lesser gem 0A0A")?;

            played.press("Quality 2")?;
            played.press("Reveal gem")?;
            shows(
                &mut played,
                "Reveal one quality 2 gem?\nCost: 1000000 gold and one unrevealed gem.",
            )?;
            assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());
            played.press("Confirm reviewed operation")?;
            mutated(&mut played, 3, &Mutation::Reveal { quality: 1 })?;
            chosen(&mut played, "Lesser gem 0A0A")?;
            played.press("Regular gem 0B0B")?;
            chosen(&mut played, "Regular gem 0B0B")?;

            // A locked gem cannot be destroyed, as in the reference's gematelier.lua.
            played.press("Lock / unlock gem")?;
            lock_sent(&mut played, 4, true)?;
            chosen(&mut played, "Regular gem 0B0B · locked")?;
            played.press("Dismantle gem")?;
            shows(&mut played, "Unlock the gem first")?;
            played.texts("no review of a locked gem", |texts| {
                !texts
                    .iter()
                    .any(|text| text == "Confirm reviewed operation")
            })?;
            assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());
            played.press("Lock / unlock gem")?;
            lock_sent(&mut played, 5, false)?;
            chosen(&mut played, "Regular gem 0B0B")?;

            let question = "Dismantle the selected gem permanently?\nReturn: 2–10 basic fragments";
            played.press("Dismantle gem")?;
            shows(&mut played, question)?;
            played.press("Cancel review")?;
            chosen(&mut played, "Regular gem 0B0B")?;
            assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());

            played.press("Dismantle gem")?;
            shows(&mut played, question)?;
            played.press("Confirm reviewed operation")?;
            mutated(&mut played, 6, &destroy)?;
            shows(&mut played, REFUSED)?;
            chosen(&mut played, "Regular gem 0B0B")?;

            played.press("Dismantle gem")?;
            played.press("Confirm reviewed operation")?;
            mutated(&mut played, 6, &destroy)?;
            chosen(&mut played, "Lesser gem 0A0A")?;
            played.texts("only the kept gem", |texts| {
                texts.iter().any(|text| text == "Lesser gem 0A0A")
                    && !texts.iter().any(|text| text.contains("0B0B"))
            })?;
        }
        Ok(())
    })
}

/// The toolbar closes the Wheel and the Atelier with it, so an open review must end as well: it
/// would keep the reopened Wheel locked.
#[test]
fn closing_the_wheel_by_its_toolbar_button_ends_the_gem_review() -> TestResult {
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
        played.press("Gem Atelier / Workshop")?;
        chosen(&mut played, "Lesser gem 0A0A")?;
        played.press("Reveal gem")?;
        let question = "Reveal one quality 1 gem?";
        shows(&mut played, question)?;
        assert!(played.client.link()?.wheel_panel().gems.review.is_some());

        played.open("wheel")?;
        played.texts("the closed Atelier", |texts| {
            !texts.iter().any(|text| text.contains(question))
        })?;
        let closed = played.client.link()?.wheel_panel();
        assert!(!closed.open, "the second click left the Wheel open");
        assert!(closed.gems.review.is_none(), "the review was left behind");
        assert!(played.unread(COMMAND_TYPE_ATELIER_MUTATE).is_empty());
        Ok(())
    })
}
