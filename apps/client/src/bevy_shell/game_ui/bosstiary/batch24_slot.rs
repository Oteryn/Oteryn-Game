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
const BOSSES: [(&str, &str); 2] = [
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

fn press(client: &mut Client, what: &str, kind: Kind) -> TestResult {
    client.click_scrolled(what, |app| action(app, kind))
}

fn payload(client: &mut Client, kind: u32) -> TestResult<Vec<u8>> {
    client.command("boss command", |command| match command {
        PlayCommand::Feature(command) if command.kind == kind => Some(command.payload),
        _ => None,
    })
}

/// `DurabilityRoot::bosstiary_slots` of the server answers a query and a change with this.
fn slots(client: &Client, status: u8, now: u64, ready: u64, second: &str) -> TestResult {
    let reply = BossSlotReply {
        details: Some(SlotDetails {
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

#[test]
fn the_picked_boss_goes_into_slot_two_after_a_refused_try() -> TestResult {
    scenario(|| {
        for size in SIZES {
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
            assert_eq!(payload(&mut client, 491)?, [3, 0]);
            slots(&client, 0, 1_000, 0, "")?;
            client.wait("two empty slots", |app| {
                let text = window_text(app);
                text.contains("Slot 1: Empty") && text.contains("Slot 2: Empty")
            })?;

            // The first press marks slot 1 when no slot is marked yet.
            for _ in 0..2 {
                if client.link()?.boss_encounter_panel().fields[1] != "2" {
                    press(&mut client, "Next slot", Kind::Slot)?;
                }
            }
            client.wait("the marked slot", |app| {
                window_text(app).contains("> Slot 2: Empty")
            })?;
            let first = client.link()?.boss_encounter_panel().fields[0].clone();
            press(&mut client, "Next slot boss", Kind::SlotBoss(false))?;
            let (key, name) = BOSSES
                .into_iter()
                .find(|(key, _)| *key != first)
                .ok_or("no other boss")?;
            client.wait("the picked boss", |app| {
                window_text(app).contains(&format!("Selected boss: {name}"))
            })?;

            let equip = Kind::Request(Intent::SlotEquipSelected);
            press(&mut client, "Equip slot", equip)?;
            let expected = [&[3, 1, 2][..], key.as_bytes()].concat();
            assert_eq!(payload(&mut client, 491)?, expected);
            // Another change of the slots is less than 490 ms old: status 3, nothing changed.
            slots(&client, 3, 1_200, 1_400, "")?;
            client.wait("the refusal", |app| {
                let text = window_text(app);
                text.contains("Wait before changing slots.") && text.contains("Slot 2: Empty")
            })?;

            press(&mut client, "Refresh", Kind::Request(Intent::SlotsDetailed))?;
            assert_eq!(payload(&mut client, 491)?, [3, 0]);
            slots(&client, 0, 2_000, 1_400, "")?;
            client.wait("the refusal gone", |app| {
                !window_text(app).contains("Wait before changing slots.")
            })?;
            press(&mut client, "Equip slot", equip)?;
            assert_eq!(payload(&mut client, 491)?, expected);
            slots(&client, 0, 2_100, 2_590, key)?;
            client.wait("the boss in slot two", |app| {
                let text = window_text(app);
                text.contains(&format!("> Slot 2: {name}")) && text.contains("Slot 1: Empty")
            })?;
        }
        Ok(())
    })
}
