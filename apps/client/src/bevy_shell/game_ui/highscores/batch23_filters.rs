//! Highscores by the pointer over a real session: the exact queries and the marked own row.
use super::{Action, Kind, dropdown::Filter};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, scenario},
    game_ui::live_client_tests::{
        Live,
        batch23_answers::{join, text_where, toolbar},
    },
};
use bevy::prelude::*;
use oteryn_session::highscores::{
    COMMAND_TYPE_HIGHSCORES_QUERY_V1, HighscoreRow, HighscoresQuery, HighscoresResult, WorldId,
    decode_highscores_query, encode_highscores_query, encode_highscores_result,
};

/// `highscores_v1.proto`: category 5 is sword, vocation 1 is knight.
const SWORD: u32 = 5;
const KNIGHT: u32 = 1;
const OWN: &str = "Knight Errant";
/// The refusal of a query the server cannot read (`HighscoresReply::Rejected`).
const REFUSED: &str = "The server refused the highscores query.";
/// The reference marks the own row with this colour (game_highscore, `#60f860`).
const MARKED: Color = Color::srgb_u8(0x60, 0xf8, 0x60);

const fn query(category: u32, vocation: u32, page: u32, snapshot_id: u64) -> HighscoresQuery {
    HighscoresQuery {
        world: None,
        page_count: true,
        details: true,
        category,
        vocation,
        page,
        snapshot_id,
    }
}

/// Every list has its own snapshot.
fn snapshot(category: u32, vocation: u32) -> u64 {
    u64::from(700 + category * 10 + vocation)
}

fn row(rank: u32) -> HighscoreRow {
    let letter = |index: u32| char::from_u32(u32::from(b'a') + index % 26).unwrap_or('a');
    HighscoreRow {
        rank: rank.into(),
        name: if rank == 57 {
            OWN.into()
        } else {
            format!("Hero {}{}", letter(rank / 26), letter(rank))
        },
        vocation: "knight".into(),
        level: 200 - rank,
        value: u64::from(200 - rank) * 1000,
    }
}

/// Page `asked.page` of a stored list, as `highscore_snapshot/reply.rs` of the durability crate
/// answers a query with details. The asking character is the 57th.
pub(super) fn answer(asked: HighscoresQuery) -> Option<Vec<u8>> {
    let mut world = [4; 16];
    world[6] = 0x70;
    world[8] = 0x80;
    let first = (asked.page - 1) * 50 + 1;
    encode_highscores_result(&HighscoresResult {
        world: Some(WorldId::decode(&world).ok()?),
        total_pages: None,
        own_page: Some(2),
        category: asked.category,
        snapshot_id: snapshot(asked.category, asked.vocation),
        computed_at: 1_700_000_000_000,
        page: asked.page,
        has_more: asked.page == 1,
        rows: (first..=if asked.page == 1 { 50 } else { 60 })
            .map(row)
            .collect(),
        own_row: Some(row(57)),
    })
    .ok()
}

/// The control with this caption that does one of these things.
fn control(app: &mut App, caption: &str, wanted: impl Fn(Kind) -> bool) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action, &Children)>()
        .iter(world)
        .find_map(|(entity, action, children)| {
            (wanted(action.kind)
                && children.iter().any(|child| {
                    world
                        .get::<Text>(child)
                        .is_some_and(|text| text.0 == caption)
                }))
            .then_some(entity)
        })
}

/// The colours of the six cells in the table line of this character.
fn line(app: &mut App, name: &str) -> Vec<Color> {
    let Some(cell) = text_where(app, |text| text == name) else {
        return Vec::new();
    };
    let world = app.world();
    world
        .get::<ChildOf>(cell)
        .and_then(|row| world.get::<Children>(row.parent()))
        .map(|cells| {
            cells
                .iter()
                .filter_map(|cell| world.get::<TextColor>(cell).map(|colour| colour.0))
                .collect()
        })
        .unwrap_or_default()
}

/// The window shows the settled answer to this filter and page.
pub(super) fn settled(app: &App, category: u32, vocation: u32, page: u32) -> bool {
    Live::play(app).is_some_and(|play| {
        let panel = play.link.highscores_panel();
        !panel.pending
            && (panel.category, panel.vocation) == (category, vocation)
            && panel.reply.is_some_and(|reply| reply.page == page)
    })
}

#[test]
fn clicked_highscore_filters_and_pages_send_their_query_and_mark_the_own_row() -> TestResult {
    scenario(|| {
        for first in [1, 2] {
            let asked = query(1, 0, first, 1);
            assert!(answer(asked).is_some(), "page {first} does not encode");
        }
        for size in SIZES {
            // The first query for the second page meets a storage fault.
            let mut fault = true;
            let mut live =
                join(size, &[6, 9], &[], "highscores")?.answered(move |kind, payload| {
                    if kind != COMMAND_TYPE_HIGHSCORES_QUERY_V1 {
                        return None;
                    }
                    let asked = decode_highscores_query(payload).ok()?;
                    if asked.page == 2 && std::mem::take(&mut fault) {
                        return None;
                    }
                    answer(asked)
                });
            live.client
                .click("the Highscores button", |app| toolbar(app, "highscores"))?;
            live.until("the first list", |app| {
                settled(app, 1, 0, 1) && !line(app, "Hero ab").is_empty()
            })?;

            live.client.click("the category", |app| {
                control(app, "Experience", |kind| {
                    kind == Kind::Menu(Filter::Category)
                })
            })?;
            live.client.click_scrolled("Sword", |app| {
                control(app, "Sword", |kind| matches!(kind, Kind::PickCategory(_)))
            })?;
            live.until("the picked category", |app| {
                control(app, "Sword", |kind| kind == Kind::Menu(Filter::Category)).is_some()
            })?;

            live.client.click("the vocation", |app| {
                control(app, "All", |kind| kind == Kind::Menu(Filter::Vocation))
            })?;
            live.client.click_scrolled("Knight", |app| {
                control(app, "Knight", |kind| matches!(kind, Kind::PickVocation(_)))
            })?;
            live.until("the picked filters", |app| {
                control(app, "Sword", |kind| kind == Kind::Menu(Filter::Category)).is_some()
                    && control(app, "Knight", |kind| kind == Kind::Menu(Filter::Vocation)).is_some()
            })?;
            // Until Submit the window keeps the old list and asks for nothing.
            assert!(settled(&live.client.app, 1, 0, 1));
            assert!(!line(&mut live.client.app, "Hero ab").is_empty());
            assert_eq!(live.sent(COMMAND_TYPE_HIGHSCORES_QUERY_V1).len(), 1);
            live.client.click("Submit", |app| {
                control(app, "Submit", |kind| kind == Kind::Submit)
            })?;
            live.until("the knights", |app| {
                settled(app, SWORD, KNIGHT, 1) && !line(app, "Hero ab").is_empty()
            })?;
            assert!(line(&mut live.client.app, OWN).is_empty());

            let next = |app: &mut App| control(app, ">", |kind| kind == Kind::Next);
            live.client.click("the next page", next)?;
            live.until("the refusal", |app| {
                text_where(app, |text| text == REFUSED).is_some()
            })?;
            assert!(
                !line(&mut live.client.app, "Hero ab").is_empty(),
                "a refused page took the shown one away"
            );
            live.client.click("the next page again", next)?;
            live.until("the second page", |app| {
                settled(app, SWORD, KNIGHT, 2) && !line(app, OWN).is_empty()
            })?;
            assert_eq!(line(&mut live.client.app, OWN), [MARKED; 6]);
            let other = line(&mut live.client.app, "Hero ca");
            assert!(
                other.len() == 6 && !other.contains(&MARKED),
                "another character's row: {other:?}"
            );
            assert!(text_where(&mut live.client.app, |text| text == REFUSED).is_none());
            for cell in ["57.", "143,000"] {
                assert!(
                    text_where(&mut live.client.app, |text| text == cell).is_some(),
                    "the table has no {cell}"
                );
            }

            let queries = [
                query(1, 0, 1, 0),
                query(SWORD, KNIGHT, 1, 0),
                query(SWORD, KNIGHT, 2, snapshot(SWORD, KNIGHT)),
                query(SWORD, KNIGHT, 2, snapshot(SWORD, KNIGHT)),
            ]
            .into_iter()
            .map(encode_highscores_query)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("{error:?}"))?;
            assert_eq!(live.sent(COMMAND_TYPE_HIGHSCORES_QUERY_V1), queries);

            live.client.click("Close", |app| {
                control(app, "Close", |kind| kind == Kind::Close)
            })?;
            live.until("the closed window", |app| {
                control(app, "Submit", |kind| kind == Kind::Submit).is_none()
            })?;
        }
        Ok(())
    })
}
