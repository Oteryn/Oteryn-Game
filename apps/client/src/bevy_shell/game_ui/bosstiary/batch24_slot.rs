//! The second boss slot gets the boss that the player picked, in the whole client.
use super::*;
use crate::{
    bevy_shell::{
        click_harness::{Client, SIZES, TestResult, scenario},
        ui::toolbar::grid::{ControlButton, Extra},
    },
    combat_input::PlayCommand,
};
use oteryn_client_runtime::boss_encounter::{
    bosstiary_slots::{BossSlotReply, SlotDetails},
    catalogue::{Entry, Page},
};

/// Key and name of the two bosses with prowess.
pub(super) const BOSSES: [(&str, &str); 2] = [
    ("oteryn:creature.faceless_bane", "Faceless Bane"),
    ("oteryn:creature.maxxenius", "Maxxenius"),
];

fn action(app: &mut App, kind: Kind) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &Action)>()
        .iter(world)
        .find_map(|(entity, action)| (action.kind == kind).then_some(entity))
}

pub(super) fn press(client: &mut Client, what: &str, kind: Kind) -> TestResult {
    client.click_scrolled(what, |app| action(app, kind))
}

pub(super) fn payload(client: &mut Client, kind: u32) -> TestResult<Vec<u8>> {
    client.command("boss command", |command| match command {
        PlayCommand::Feature(command) if command.kind == kind => Some(command.payload),
        _ => None,
    })
}

/// The row or tile of the boss with this name in one of the three lists.
pub(super) fn boss_cell(app: &mut App, list: usize, name: &str) -> Option<Entity> {
    let index = (app.world().get_resource::<State>()?.rows[list].0.iter())
        .position(|row| row.name == name)?;
    let world = app.world_mut();
    let shown = world
        .query::<(Entity, &BossList)>()
        .iter(world)
        .find_map(|(entity, shown)| (shown.0 == list).then_some(entity))?;
    world
        .query::<(Entity, &parts::Cell)>()
        .iter(world)
        .find_map(|(entity, cell)| {
            (cell.list() == shown && cell.index() == Some(index)).then_some(entity)
        })
}

/// Clicks a boss in one of the lists.
pub(super) fn choose(client: &mut Client, list: usize, name: &str) -> TestResult {
    client.click(name, |app| boss_cell(app, list, name))
}

pub(super) fn open_tab(client: &mut Client, tab: BossTab) -> TestResult {
    client.click(&format!("the {tab:?} tab"), |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &TabButton)>()
            .iter(world)
            .find_map(|(entity, button)| (button.1 == tab).then_some(entity))
    })
}

/// The window as its toolbar button opens it, with the two bosses and the slots asked for.
pub(super) fn open(size: [u32; 2]) -> TestResult<Client> {
    let mut client = Client::new(size, |_, outbox| {
        outbox.bevy_bosstiary_initialize();
        Ok(())
    })?;
    client.click("Boss Slots", |app| {
        let world = app.world_mut();
        world
            .query::<(Entity, &ControlButton)>()
            .iter(world)
            .find_map(|(entity, button)| {
                matches!(button, ControlButton::Extra(Extra::BossSlots)).then_some(entity)
            })
    })?;
    payload(&mut client, 133)?;
    let page = Page {
        next: None,
        points: 1500,
        entries: BOSSES
            .map(|(key, name)| Entry {
                key: key.into(),
                name: name.into(),
                category: 1,
                kills: 5,
                thresholds: [5, 10, 20],
                points: [10, 30, 60],
                look: 1,
                object: false,
            })
            .into(),
    };
    client
        .outbox
        .bevy_bosstiary_result(&accepted(page.encode().ok_or("catalogue")?));
    assert_eq!(payload(&mut client, 491)?, [4, 0]);
    Ok(client)
}

/// `DurabilityRoot::bosstiary_slots` of the server answers a query and a change with this.
fn slots(client: &Client, status: u8, now: u64, ready: u64, second: &str) -> TestResult {
    let reply = BossSlotReply {
        details: Some(SlotDetails {
            progress: None,
            base_bonus: 50,
            bonuses: [0, if second.is_empty() { 0 } else { 50 }],
            boosted: String::new(),
            now,
        }),
        status,
        // 1500 boss points unlock the second slot.
        unlocked: 0b11,
        bonus: 50,
        points: 1500,
        remove_fee: 0,
        ready_at_ms: ready,
        bosses: [String::new(), second.to_owned()],
    };
    client
        .outbox
        .bevy_bosstiary_result(&accepted(reply.encode().ok_or("slots")?));
    Ok(())
}

/// The texts of the slots page stay inside their boxes in the longest language too.
#[test]
fn the_slots_page_holds_its_texts_in_polish() -> TestResult {
    use crate::bevy_shell::click_harness::options_page::named;
    use crate::bevy_shell::game_ui::market::tests::window_sizes::{SCREENS, texts_fit};
    use oteryn_client_ui::localization::{Language, with_language};
    scenario(|| {
        for size in SCREENS {
            for language in [Language::En, Language::Pl] {
                with_language(language, || -> TestResult {
                    let mut client = open(size)?;
                    slots(&client, 0, 1_000, 0, BOSSES[1].0)?;
                    client.shown("the progress", |app| named(app, "bosstiary.progress"))?;
                    for _ in 0..5 {
                        client.app.update();
                    }
                    // The boss stands on its pedestal.
                    client.shown("the pedestal", |app| named(app, "bosstiary.boss.stand"))?;
                    for part in ["bosstiary.progress", "bosstiary.slot.0", "bosstiary.slot.1"] {
                        texts_fit(&mut client.app, part)?;
                    }
                    Ok(())
                })?;
            }
        }
        Ok(())
    })
}

#[test]
fn the_picked_boss_goes_into_slot_two_after_a_refused_try() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = open(size)?;
            slots(&client, 0, 1_000, 0, "")?;
            client.wait("two empty slots", |app| {
                let text = window_text(app);
                text.contains("Slot 1: Select Boss") && text.contains("Slot 2: Select Boss")
            })?;

            // "Select" takes no click before a boss is picked, and typing takes a pick back.
            let [(_, first), (key, name)] = BOSSES;
            client.wait("Select without a pick", select_waits)?;
            choose(&mut client, 1, first)?;
            client.option_type("the search of slot two", |app| find(app, 1), "maxx")?;
            client.wait("one boss in the list", |app| {
                let state = app.world().resource::<State>();
                state.rows[1].0.len() == 1
                    && state.rows[1].1.is_none()
                    && state.rows[0].0.len() == 2
            })?;
            client.wait("Select without a pick", select_waits)?;

            choose(&mut client, 1, name)?;
            press(&mut client, "Select", Kind::Select(1))?;
            let expected = [&[3, 1, 2][..], key.as_bytes()].concat();
            // The presses without a pick sent nothing: this is the next slot command.
            assert_eq!(payload(&mut client, 491)?, expected);
            // Another change of the slots is less than 490 ms old: status 3, nothing changed.
            slots(&client, 3, 1_200, 1_400, "")?;
            client.wait("the refusal", |app| {
                let text = window_text(app);
                text.contains("Wait before changing slots.") && text.contains("Slot 2: Select Boss")
            })?;

            // The pick stays. The slots are read again first, because their time was not over.
            press(&mut client, "Select", Kind::Select(1))?;
            assert_eq!(payload(&mut client, 491)?, [4, 0]);
            slots(&client, 0, 2_000, 1_400, "")?;
            assert_eq!(payload(&mut client, 491)?, expected);
            slots(&client, 0, 2_100, 2_590, key)?;
            client.wait("the boss in slot two", |app| {
                let text = window_text(app);
                text.contains(&format!("Slot 2: {name}"))
                    && text.contains("Slot 1: Select Boss")
                    && !text.contains("Wait before changing slots.")
                    && app.world().resource::<State>().rows[0].0.len() == 1
            })?;
        }
        Ok(())
    })
}

/// Whether "Select" of the second slot is shown but cannot be pressed.
fn select_waits(app: &mut App) -> bool {
    action(app, Kind::Select(1))
        .is_some_and(|entity| app.world().get::<InteractionDisabled>(entity).is_some())
}

fn find(app: &mut App, list: usize) -> Option<Entity> {
    let world = app.world_mut();
    world
        .query::<(Entity, &BossFind)>()
        .iter(world)
        .find_map(|(entity, find)| (find.0 == list).then_some(entity))
}
