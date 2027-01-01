//! The Task Board opened and clicked over a real session: bounties, the shop, the talisman
//! and the Soulseal fights.
use crate::bevy_shell::{
    click_harness::{
        SIZES, TestResult,
        player_keys::{PlayerKey, button_captioned},
        scenario,
    },
    game_ui::live_client_tests::Live,
};
use bevy::prelude::*;
use oteryn_client_ui::task_board::task_board::{
    CAPABILITY_TASK_BOARD_V1, COMMAND_TYPE_TASK_BOARD,
    full::{Bounty, BountyOffer, ListSlot, Reply, ShopOffer, TalismanPath, Weekly, encode_reply},
    soulpit,
};

mod batch32_elite;
mod layout;
mod questions;

/// The query of the whole board: action, selection and an empty race.
const REFRESH: [u8; 6] = [8, 4, 16, 0, 26, 0];

fn bounty(race: &str, required: u32, points: u32, grade: u8) -> BountyOffer {
    BountyOffer {
        elite: false,
        dust: 0,
        race: format!("oteryn:creature.{race}"),
        required,
        experience: 5000,
        points,
        grade,
    }
}

/// The first six offers of `content/quests/task-board-catalogue.json`: outfits 1907 and 1282.
fn shop() -> Vec<ShopOffer> {
    (0..6)
        .map(|index| {
            let addon = index % 3;
            ShopOffer {
                index,
                kind: 2,
                price: if addon == 0 { 100_000 } else { 35_000 },
                primary: if index < 3 { 1907 } else { 1282 },
                secondary: 0,
                addon: u8::try_from(addon).unwrap_or(0),
                bought: false,
            }
        })
        .collect()
}

/// A character without a weekly board, with three bounties to choose from.
fn board() -> Reply {
    Reply {
        refusal: 0,
        period: 42,
        points: 250_000,
        bounty_points: 40,
        soulseals: 60,
        weekly: Weekly {
            started: false,
            difficulty: 0,
            expanded: false,
            multiplier: 1,
            kill_experience: 0,
            delivery_experience: 0,
            pending_points: 0,
            pending_soulseals: 0,
            kills: Vec::new(),
            deliveries: Vec::new(),
        },
        weekly_results: None,
        bounty: Bounty {
            elite: false,
            state: 1,
            difficulty: 1,
            selected: 0,
            current: 0,
            rerolls: 2,
            daily_reroll_at: 0,
            daily_bounty_claimed_for_committed_reset: false,
            offers: vec![
                bounty("rotworm", 50, 5, 0),
                bounty("cyclops", 75, 12, 1),
                bounty("dragon", 150, 30, 2),
            ],
            active: None,
            lists: (0..5)
                .map(|slot| ListSlot {
                    unlocked: slot == 0,
                    preferred: String::new(),
                    unwanted: String::new(),
                })
                .collect(),
        },
        // `quest/task_board.rs`: a level costs 5 + 12 points for each level before it.
        talisman: [
            path(0, 0, 5),
            path(2, 350, 29),
            path(0, 0, 5),
            path(0, 0, 5),
        ],
        shop: shop(),
    }
}

const fn path(level: u16, bonus: u16, next_cost: u16) -> TalismanPath {
    TalismanPath {
        level,
        bonus,
        next_cost,
    }
}

/// `dispatch-progression`, `gameplay_transport/task_board.rs`, sends the whole board from the
/// database after every action, a refused one included.
fn answers(live: &mut Live, id: u64, reply: &Reply) -> TestResult {
    let payload = encode_reply(reply).map_err(|error| format!("{error:?}"))?;
    live.server.accept(id, &payload)
}

fn open(size: [u32; 2], reply: &Reply) -> TestResult<Live> {
    let mut live = Live::opened_by(size, "tasks", &[CAPABILITY_TASK_BOARD_V1], &[])?;
    let id = live.asks_for("the board", COMMAND_TYPE_TASK_BOARD, &REFRESH)?;
    answers(&mut live, id, reply)?;
    Ok(live)
}

/// The button whose caption starts so.
fn row(app: &mut App, start: &str) -> Option<Entity> {
    let world = app.world_mut();
    let captions: Vec<String> = world
        .query::<&Text>()
        .iter(world)
        .filter(|text| text.0.starts_with(start))
        .map(|text| text.0.clone())
        .collect();
    captions
        .iter()
        .find_map(|caption| button_captioned(app, caption))
        .or_else(|| card_button(app, start))
}

/// The nodes of the cards whose name fits, with everything inside them.
fn cards(app: &mut App, fits: impl Fn(&str) -> bool) -> Vec<Vec<Entity>> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Name)>()
        .iter(world)
        .filter(|(_, name)| fits(name.as_str()))
        .map(|(entity, _)| {
            let mut nodes = vec![entity];
            let mut next = 0;
            while let Some(&node) = nodes.get(next) {
                nodes.extend(world.get::<Children>(node).into_iter().flatten().copied());
                next += 1;
            }
            nodes
        })
        .collect()
}

/// The button of the card whose name starts so, while it can be pressed.
fn card_button(app: &mut App, start: &str) -> Option<Entity> {
    let cards = cards(app, |name| name.starts_with(start));
    let world = app.world();
    cards.into_iter().flatten().find(|&node| {
        world.get::<bevy::ui_widgets::Button>(node).is_some()
            && world.get::<bevy::ui::InteractionDisabled>(node).is_none()
    })
}

/// Whether the card of this name shows all these lines.
fn card_reads(app: &mut App, name: &str, lines: &[&str]) -> bool {
    let cards = cards(app, |card| card == name);
    let world = app.world();
    cards.iter().any(|nodes| {
        lines.iter().all(|line| {
            nodes
                .iter()
                .any(|&node| world.get::<Text>(node).is_some_and(|text| text.0 == *line))
        })
    })
}

fn shows_card(live: &mut Live, name: &str, lines: &[&str]) -> TestResult {
    live.client.wait(name, |app| card_reads(app, name, lines))
}

fn press(live: &mut Live, start: &str) -> TestResult {
    live.client.option_press(start, |app| row(app, start))
}

/// The button with exactly this caption; an offer of the shop starts like the shop's tab.
fn press_exactly(live: &mut Live, caption: &str) -> TestResult {
    live.client
        .option_press(caption, |app| button_captioned(app, caption))
}

#[test]
fn the_second_bounty_is_taken_and_its_reward_claimed_when_done() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut reply = board();
            let mut live = open(size, &reply)?;
            shows_card(
                &mut live,
                "rotworm: 0/50 | Ordinary | Available",
                &[
                    "Rotworm",
                    "0/50 kills",
                    "Ordinary",
                    "Reward: 5,000 XP",
                    "Select task",
                ],
            )?;

            press(&mut live, "dragon: 0/150 | Gold | Available")?;
            let third = [8, 8, 16, 2, 26, 0];
            let id = live.asks_for("the third bounty", COMMAND_TYPE_TASK_BOARD, &third)?;
            reply.refusal = 2;
            answers(&mut live, id, &reply)?;
            live.shows("The server refused: task or bounty is not in the required state")?;

            press(&mut live, "cyclops: 0/75 | Silver | Available")?;
            let second = [8, 8, 16, 1, 26, 0];
            let id = live.asks_for("the second bounty", COMMAND_TYPE_TASK_BOARD, &second)?;
            // The rules clear the offers and keep the chosen one, not yet begun.
            reply.refusal = 0;
            reply.bounty.state = 2;
            reply.bounty.selected = 2;
            reply.bounty.offers.clear();
            reply.bounty.active = Some(bounty("cyclops", 75, 12, 1));
            answers(&mut live, id, &reply)?;
            shows_card(
                &mut live,
                "Active: cyclops: 0/75 | Silver | Active",
                &["Cyclops", "0/75 kills", "Silver", "In progress"],
            )?;
            assert!(!live.says("Dragon"), "an offer that is gone");
            assert!(
                row(&mut live.client.app, "Active: cyclops").is_none()
                    && !live.says("Claim reward"),
                "a reward before the last kill"
            );

            press(&mut live, "Refresh")?;
            let id = live.asks_for("the kills", COMMAND_TYPE_TASK_BOARD, &REFRESH)?;
            reply.bounty.state = 3;
            reply.bounty.current = 75;
            answers(&mut live, id, &reply)?;
            shows_card(
                &mut live,
                "Active: cyclops: 75/75 | Silver | Completed",
                &["75/75 kills", "Claim reward"],
            )?;

            // The open question about a reroll gives way, so Enter claims and never rerolls.
            press(&mut live, "Reroll (1 token)")?;
            live.shows("Reroll these tasks for 1 token?")?;
            press(&mut live, "Claim reward")?;
            live.shows("Claim reward for completing the bounty task?")?;
            assert!(!live.says("Reroll these tasks for 1 token?"));
            live.client.player_key(PlayerKey::ENTER)?;
            let claim = [8, 9, 16, 0, 26, 0];
            let id = live.asks_for("the reward", COMMAND_TYPE_TASK_BOARD, &claim)?;
            // The claim pays twelve points and a token and draws three new offers.
            reply = board();
            reply.bounty_points = 52;
            reply.bounty.rerolls = 3;
            reply.bounty.offers[0] = bounty("minotaur", 60, 6, 0);
            answers(&mut live, id, &reply)?;
            shows_card(
                &mut live,
                "minotaur: 0/60 | Ordinary | Available",
                &["Minotaur", "0/60 kills", "Select task"],
            )?;
            live.shows("Reroll Tokens: 3 / 10")?;
            assert!(
                !live.says("Claim reward") && !live.says("cyclops: 75"),
                "the bounty that was claimed"
            );
            press_exactly(&mut live, "Hunting Task Shop")?;
            live.shows("Points: 250,000 | Bounty points: 52 | Soulseals: 60")?;
        }
        Ok(())
    })
}

#[test]
fn an_outfit_is_bought_for_the_points_the_server_reports() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut reply = board();
            let mut live = open(size, &reply)?;
            press_exactly(&mut live, "Hunting Task Shop")?;
            live.shows("Points: 250,000 | Bounty points: 40 | Soulseals: 60")?;

            // Cancelled: the next command must be another one.
            press(&mut live, "Shop 2 — Feral Trapper (Addon 1)")?;
            press_exactly(&mut live, "Cancel")?;

            press(&mut live, "Shop 5 — Falconer (Addon 1)")?;
            live.shows("Confirm purchase of Falconer (Addon 1) for 35,000 points?")?;
            press_exactly(&mut live, "Confirm")?;
            let addon = [8, 16, 16, 4, 26, 0];
            let id = live.asks_for("the addon", COMMAND_TYPE_TASK_BOARD, &addon)?;
            reply.refusal = 8;
            answers(&mut live, id, &reply)?;
            live.shows("The server refused: the base outfit is required for this addon")?;
            live.shows("Points: 250,000 | Bounty points: 40 | Soulseals: 60")?;

            press(&mut live, "Shop 4 — Falconer (Base Outfit)")?;
            live.shows("Confirm purchase of Falconer (Base Outfit) for 100,000 points?")?;
            press_exactly(&mut live, "Confirm")?;
            let outfit = [8, 16, 16, 3, 26, 0];
            let id = live.asks_for("the outfit", COMMAND_TYPE_TASK_BOARD, &outfit)?;
            assert!(
                live.says("Points: 250,000 |"),
                "points counted before the server's reply"
            );
            // The points of a weekly reward have come in since the last reply.
            reply.refusal = 0;
            reply.points = 152_500;
            reply.shop[3].bought = true;
            answers(&mut live, id, &reply)?;
            live.shows("Points: 152,500 | Bounty points: 40 | Soulseals: 60")?;
            shows_card(
                &mut live,
                "Shop 4 — Falconer (Base Outfit)\n  Reward 1282 / 0 (addon 0)\n  100000 task \
                 points — Already owned",
                &[
                    "Falconer (Base Outfit)",
                    "100,000 task points",
                    "Already owned",
                ],
            )?;
            assert!(
                row(&mut live.client.app, "Shop 4 —").is_none(),
                "an owned outfit is for sale"
            );
        }
        Ok(())
    })
}

#[test]
fn the_second_talisman_path_is_upgraded_until_the_points_run_out() -> TestResult {
    scenario(|| {
        let mut reply = board();
        let mut live = open(SIZES[0], &reply)?;
        shows_card(
            &mut live,
            "Talisman 2 (Life leech): level 2, bonus 3.50%, next cost 29",
            &[
                "Life leech",
                "Level 2",
                "Bonus: 3.50%",
                "Upgrade to 4.00%",
                "29",
            ],
        )?;
        let upgrade = [8, 18, 16, 1, 26, 0];

        press_exactly(&mut live, "Upgrade to 4.00%")?;
        let id = live.asks_for("the third level", COMMAND_TYPE_TASK_BOARD, &upgrade)?;
        reply.bounty_points = 11;
        reply.talisman[1] = path(3, 400, 41);
        answers(&mut live, id, &reply)?;
        let third = "Talisman 2 (Life leech): level 3, bonus 4.00%, next cost 41";
        let lines = ["Level 3", "Bonus: 4.00%", "Upgrade to 4.50%", "41"];
        shows_card(&mut live, third, &lines)?;
        live.shows("Bounty points: 11")?;
        assert!(
            card_button(&mut live.client.app, "Talisman 2").is_none(),
            "11 points do not pay for a level of 41"
        );

        // The highest level has nothing left to buy.
        press_exactly(&mut live, "Refresh")?;
        let id = live.asks_for("the board again", COMMAND_TYPE_TASK_BOARD, &REFRESH)?;
        reply.bounty_points = 60_000;
        reply.talisman[1] = path(355, 5000, 0);
        answers(&mut live, id, &reply)?;
        let last = "Talisman 2 (Life leech): level 355, bonus 50.00%, next cost 0";
        shows_card(&mut live, last, &["Level 355", "MAX"])?;
        assert!(card_button(&mut live.client.app, "Talisman 2").is_none());
        Ok(())
    })
}

/// `task_board/soulseals.rs` of `dispatch-progression` answers the fights with this frame.
fn fights(
    status: soulpit::Status,
    balance: Option<u64>,
    permit: Option<u8>,
    reason: &str,
) -> TestResult<Vec<u8>> {
    let listed = status == soulpit::Status::Catalogue;
    let entries: Vec<_> = [(21, "Rat", 1), (22, "Cyclops", 2), (34, "Dragon", 3)]
        .into_iter()
        .filter(|_| listed)
        .map(|(race, name, stars)| soulpit::Fight {
            race,
            name: name.into(),
            stars,
            cost: (u16::from(stars) + 1) * 10,
        })
        .collect();
    let reply = soulpit::Reply {
        status,
        balance,
        authorization: permit.map(|byte| [byte; 16]),
        next: None,
        total: if listed { 3 } else { 0 },
        // `content/encounters/soulpit-arena.json`.
        rules: soulpit::EntryRules {
            required_level: 8,
            time_limit_seconds: 600,
            authorization_ms: 10_000,
        },
        entries,
        reason: reason.into(),
    };
    Ok(reply.encode().map_err(|error| format!("{error:?}"))?)
}

/// Picks the Dragon and confirms; the request carries this permit and race 34.
fn enter_dragon(live: &mut Live, permit: u8) -> TestResult<u64> {
    press_exactly(live, "Dragon")?;
    live.shows("Enter a solo fight against Dragon for 40 Soulseals?")?;
    press_exactly(live, "Confirm")?;
    let mut enter = vec![1, 1];
    enter.extend([permit; 16]);
    enter.extend([34, 0]);
    live.asks_for("the Dragon", soulpit::COMMAND_TYPE, &enter)
}

#[test]
fn a_soulseal_fight_is_entered_with_the_newest_permit() -> TestResult {
    use soulpit::Status;
    const CATALOGUE: [u8; 4] = [1, 0, 0, 0];
    scenario(|| {
        let mut live = open(SIZES[0], &board())?;
        press_exactly(&mut live, "Soulseals")?;
        let id = live.asks_for("the fights", soulpit::COMMAND_TYPE, &CATALOGUE)?;
        live.server
            .accept(id, &fights(Status::Catalogue, Some(60), Some(7), "")?)?;
        live.shows("Soulseals: 60")?;

        let id = enter_dragon(&mut live, 7)?;
        let reason = "Entrance authorization expired or was already used; refresh the catalogue";
        live.server
            .accept(id, &fights(Status::Refused, None, None, reason)?)?;
        live.shows(reason)?;
        live.shows("Soulseals: unavailable")?;

        press_exactly(&mut live, "Refresh")?;
        let id = live.asks_for("the fights again", soulpit::COMMAND_TYPE, &CATALOGUE)?;
        live.server
            .accept(id, &fights(Status::Catalogue, Some(60), Some(9), "")?)?;
        live.shows("Soulseals: 60")?;

        let id = enter_dragon(&mut live, 9)?;
        live.server
            .accept(id, &fights(Status::Started, Some(20), None, "")?)?;
        live.shows("Fight entry committed by the server")?;
        live.shows("Soulseals: 20")
    })
}
