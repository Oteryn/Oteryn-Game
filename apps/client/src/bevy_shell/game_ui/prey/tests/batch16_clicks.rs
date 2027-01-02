//! The prey window opened, clicked and typed into over a real session.
use super::{Action, Intent, Kind, prey_reply};
use crate::bevy_shell::{
    click_harness::{SIZES, TestResult, options_page::named, player_keys::PlayerKey, scenario},
    game_ui::live_client_tests::{Live, batch36_layout::SCREENS},
};
use bevy::prelude::*;
use oteryn_client_ui::localization::{Language, with_language};
use oteryn_session::{
    prey::{self, COMMAND_TYPE_PREY, Reply, Request},
    refusal_detail::{
        CAPABILITY_COMMAND_REFUSAL_DETAIL_V1, CAPABILITY_REFUSAL_DETAIL_V1, RefusalDetail,
        append_command_refusal_detail,
    },
};

const CAPABILITIES: [u32; 3] = [
    CAPABILITY_REFUSAL_DETAIL_V1,
    prey::CAPABILITY_PREY_V1,
    CAPABILITY_COMMAND_REFUSAL_DETAIL_V1,
];
/// The server offers nine creatures for an empty slot.
const OFFERED: [&str; 9] = [
    "rat",
    "cave_rat",
    "wolf",
    "troll",
    "orc",
    "bear",
    "cyclops",
    "dragon",
    "giant_spider",
];

/// Slot 1 hunts a dragon, slot 2 waits for a choice and slot 3 is locked.
fn offering() -> TestResult<Reply> {
    let mut reply = prey_reply(5, 0);
    reply.slots.get_mut(1).ok_or("slot 2")?.creatures = OFFERED
        .iter()
        .map(|name| format!("oteryn:creature.{name}"))
        .collect();
    Ok(reply)
}

/// Slot 2 hunts this creature with 14% defense for two hours.
fn hunting(creature: &str, wildcards: u8, option: u8) -> TestResult<Reply> {
    let mut reply = prey_reply(wildcards, 0);
    let slot = reply.slots.get_mut(1).ok_or("slot 2")?;
    slot.state = 2;
    slot.creatures = Vec::new();
    slot.selected = format!("oteryn:creature.{creature}");
    (slot.bonus, slot.grade, slot.percent) = (2, 2, 14);
    (slot.hunting_seconds, slot.option) = (7200, option);
    Ok(reply)
}

/// `dispatch-progression`, `gameplay_transport/prey.rs`, answers every request with this frame.
fn encoded(reply: &Reply) -> TestResult<Vec<u8>> {
    Ok(prey::encode_reply(reply).map_err(|error| format!("{error:?}"))?)
}

fn request(request: &Request) -> TestResult<Vec<u8>> {
    Ok(prey::encode_request(request).map_err(|error| format!("{error:?}"))?)
}

fn open(size: [u32; 2], reply: &Reply) -> TestResult<Live> {
    let mut live = Live::opened_by(size, "prey", &CAPABILITIES, &[])?;
    let id = live.asks_for("the slots", COMMAND_TYPE_PREY, &request(&Request::Query)?)?;
    live.server.accept(id, &encoded(reply)?)?;
    Ok(live)
}

/// After a change the client reads the slots again.
fn reads_again(live: &mut Live, reply: &Reply) -> TestResult {
    let id = live.asks_for(
        "the new slots",
        COMMAND_TYPE_PREY,
        &request(&Request::Query)?,
    )?;
    live.server.accept(id, &encoded(reply)?)
}

fn control(app: &mut App, wanted: &Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| (action.kind == *wanted).then_some(entity))
}

/// Clicks the button and then the one that confirms it; nothing is sent before the second.
fn confirmed(
    live: &mut Live,
    button: &Kind,
    question: &str,
    confirm: &Kind,
    wanted: &Request,
) -> TestResult<u64> {
    let what = format!("{button:?}");
    live.client
        .click_scrolled(&what, |app| control(app, button))?;
    live.shows(question)?;
    live.client
        .click_scrolled("the confirmation", |app| control(app, confirm))?;
    live.asks_for(&what, COMMAND_TYPE_PREY, &request(wanted)?)
}

#[test]
fn the_fourth_monster_of_slot_two_is_chosen_and_then_hunted() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size, &offering()?)?;
            live.client
                .click_scrolled("the troll", |app| named(app, "prey.candidate.2.4"))?;
            // The choice only marks the creature; another one can still be clicked.
            live.shows("Slot 2 · Troll")?;
            live.client
                .click_scrolled("the rat", |app| named(app, "prey.candidate.2.1"))?;
            live.shows("Slot 2 · Rat")?;
            live.client
                .click_scrolled("the troll", |app| named(app, "prey.candidate.2.4"))?;
            live.client
                .click_scrolled("Choose", |app| named(app, "prey.choose.2"))?;
            let id = live.asks_for(
                "the choice",
                COMMAND_TYPE_PREY,
                &request(&Request::Select { slot: 2, index: 4 })?,
            )?;
            let hunted = hunting("troll", 5, 0)?;
            live.server.accept(id, &encoded(&hunted)?)?;
            reads_again(&mut live, &hunted)?;
            live.shows("Slot 2 · Active")?;
            live.shows("Troll · Defense +14% · 2/10 · 02:00")?;
        }
        Ok(())
    })
}

#[test]
fn a_typed_creature_costs_five_wildcards_and_a_refusal_keeps_the_offer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut live = open(size, &offering()?)?;
            let pay = |app: &mut App| named(app, "prey.wildcard.choose.2");
            let question = "Are you sure you want to use 5 of your remaining 5 Prey Wildcards?";
            live.client.click_scrolled("any creature", pay)?;
            live.shows(question)?;
            live.client.player_key(PlayerKey::ESCAPE)?;
            live.client
                .wait("the offer again", |app| pay(app).is_some())?;
            live.client.click_scrolled("any creature", pay)?;
            live.shows(question)?;
            live.client.player_key(PlayerKey::ENTER)?;
            let field = |app: &mut App| named(app, "prey.wildcard.creature.2");
            live.client.option_type("the name", field, "zzz")?;
            let first = |app: &mut App| named(app, "prey.catalogue.oteryn:creature.dragon_lord");
            live.client
                .wait("no creature", |app| first(app).is_none())?;
            live.client.click("the cross of the search", |app| {
                named(app, "Clear the search")
            })?;
            live.client
                .wait("every creature", |app| first(app).is_some())?;
            live.client.option_type("the name", field, "dragon lo")?;
            live.client.click_scrolled("dragon lord", |app| {
                named(app, "prey.catalogue.oteryn:creature.dragon_lord")
            })?;
            live.client
                .click_scrolled("Choose", |app| named(app, "prey.choose.2"))?;
            let id = live.asks_for(
                "the typed creature",
                COMMAND_TYPE_PREY,
                &request(&Request::SelectAny {
                    slot: 2,
                    creature: "oteryn:creature.dragon_lord".into(),
                })?,
            )?;
            // `refusal_detail` of the same server file, for a creature hunted in slot 1.
            let mut refusal = Vec::new();
            append_command_refusal_detail(
                &mut refusal,
                &CAPABILITIES,
                RefusalDetail::AlreadySelected,
            );
            live.server.refuse(id, &refusal)?;
            reads_again(&mut live, &offering()?)?;
            live.shows("This creature is already selected in another Prey slot.")?;
            live.shows("Slot 2 · Inactive")?;
            live.shows("Prey Wildcards: 5 / 52")?;
        }
        Ok(())
    })
}

#[test]
fn slot_two_rerolls_its_bonus_and_list_and_switches_auto_and_lock() -> TestResult {
    scenario(|| {
        let mut live = open(SIZES[0], &hunting("troll", 9, 0)?)?;
        let answer = |live: &mut Live, id: u64, reply: &Reply| {
            live.server.accept(id, &encoded(reply)?)?;
            reads_again(live, reply)
        };

        let bonus = Intent::BonusReroll { slot: 2 };
        let id = confirmed(
            &mut live,
            &Kind::Send(bonus.clone()),
            "Reroll bonus in slot 2 for 1 Wildcard?",
            &Kind::ConfirmAny(bonus),
            &Request::BonusReroll { slot: 2 },
        )?;
        let mut rolled = hunting("troll", 8, 0)?;
        let slot = rolled.slots.get_mut(1).ok_or("slot 2")?;
        (slot.bonus, slot.grade, slot.percent) = (3, 3, 16);
        answer(&mut live, id, &rolled)?;
        live.shows("Troll · Experience +16% · 3/10 · 02:00")?;
        live.shows("Prey Wildcards: 8 / 52")?;

        for (option, name, cost) in [(1, "automatic bonus reroll", 1), (2, "locked bonus", 5)] {
            let set = Intent::SetOption { slot: 2, option };
            let id = confirmed(
                &mut live,
                &Kind::Send(set.clone()),
                &format!("Enable {name} in slot 2? Costs {cost} Wildcards per renewal."),
                &Kind::ConfirmAny(set),
                &Request::SetOption { slot: 2, option },
            )?;
            answer(&mut live, id, &hunting("troll", 8, option)?)?;
            // The ticked box takes its option off, which costs nothing and asks nothing.
            let off = Kind::Send(Intent::SetOption { slot: 2, option: 0 });
            live.client
                .click_scrolled("the ticked option", |app| control(app, &off))?;
            let id = live.asks_for(
                "the option off",
                COMMAND_TYPE_PREY,
                &request(&Request::SetOption { slot: 2, option: 0 })?,
            )?;
            answer(&mut live, id, &hunting("troll", 8, 0)?)?;
        }

        let id = confirmed(
            &mut live,
            &Kind::Reroll(2),
            "Reroll the creature list in slot 2? Free list reroll available. The current hunt ends and the bonus stays.",
            &Kind::Confirm,
            &Request::ListReroll { slot: 2 },
        )?;
        answer(&mut live, id, &offering()?)?;
        live.shows("Slot 2 · Inactive")?;
        live.client.wait("the ninth creature", |app| {
            named(app, "prey.candidate.2.9").is_some()
        })
    })
}

#[test]
fn the_prey_window_has_the_sizes_of_the_original() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            for language in [Language::En, Language::Pl] {
                with_language(language, || -> TestResult {
                    let mut live = open(size, &offering()?)?;
                    live.client.wait("the offer", |app| {
                        named(app, "prey.candidate.2.1").is_some()
                    })?;
                    let window = live.measures("prey.frame", 698., 563.)?;
                    let tab = live.measures("prey.tab", 666., 36.)?;
                    assert!((tab.min.y - window.min.y - 29.).abs() <= 1., "{size:?}");
                    let mut edge = window.min.x + 16.;
                    for slot in 1..=3 {
                        let card = live.measures(&format!("prey.slot.{slot}"), 218., 329.)?;
                        assert!((card.min.x - edge).abs() <= 1., "{size:?} {slot}: {card:?}");
                        assert!((card.min.y - window.min.y - 70.).abs() <= 1., "{size:?}");
                        edge = card.max.x + 6.;
                    }
                    live.measures("prey.creature.1", 134., 134.)?;
                    live.measures("prey.bonus.1", 66., 134.)?;
                    live.measures("prey.time.1", 204., 20.)?;
                    live.measures("prey.face.2", 204., 204.)?;
                    live.measures("prey.nobody", 134., 134.)?;
                    live.measures("prey.nobonus", 66., 134.)?;
                    let first = live.measures("prey.candidate.2.1", 66., 66.)?;
                    let third = live.measures("prey.candidate.2.3", 66., 66.)?;
                    let fourth = live.measures("prey.candidate.2.4", 66., 66.)?;
                    assert!((third.min.y - first.min.y).abs() <= 1., "{size:?}");
                    assert!((fourth.min.y - first.max.y).abs() <= 1., "{size:?}");
                    live.measures("prey.details", 666., 101.)?;
                    let footer = live.measures("prey.footer", 666., 32.)?;
                    assert!((window.max.y - footer.max.y - 16.).abs() <= 1., "{size:?}");
                    live.texts_fit("prey.frame")?;

                    Ok(())
                })?;
            }
        }
        Ok(())
    })
}

#[test]
fn the_box_explains_what_the_pointer_is_on() -> TestResult {
    scenario(|| {
        for size in SCREENS {
            let mut live = open(size, &offering()?)?;
            live.client
                .reach("the troll", |app| named(app, "prey.candidate.2.4"))?;
            live.shows("Select · Troll")?;
            live.client
                .reach("any creature", |app| named(app, "prey.wildcard.choose.2"))?;
            live.shows("Lets you choose from all creatures.")?;
            live.client
                .reach("the bonus", |app| named(app, "prey.bonus.1"))?;
            live.shows("You deal +19% extra damage against your prey creature.")?;
            live.client
                .reach("the locked slot", |app| named(app, "prey.nobonus"))?;
            live.shows("This prey is not available for your character yet.")?;
            live.measures("prey.details", 666., 101.)?;
            live.texts_fit("prey.details")?;
        }
        Ok(())
    })
}
