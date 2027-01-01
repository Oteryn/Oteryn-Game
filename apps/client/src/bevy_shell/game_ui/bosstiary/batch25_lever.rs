//! The lever names the boss that the player picked, and a boss leaves its slot only after the
//! confirmation, in the whole client.
use super::{
    batch24_slot::{BOSSES, open, payload, press},
    *,
};
use crate::bevy_shell::click_harness::{Client, SIZES, TestResult, scenario};
use oteryn_client_runtime::boss_encounter::{
    BossActivityRefusal, BossActivityReply,
    bosstiary_slots::{BossSlotReply, SlotDetails},
    encode_boss_activity_reply, encode_boss_key,
};

const QUESTION: &str = "Remove the boss from slot 2 for 100000 gold?";

/// `DurabilityRoot::bosstiary_slots` of the server answers a query and a change with this.
fn slots(
    client: &Client,
    (status, fee, ready): (u8, u64, u64),
    now: u64,
    second: &str,
) -> TestResult {
    let reply = BossSlotReply {
        details: Some(SlotDetails {
            progress: None,
            base_bonus: 50,
            bonuses: [50, if second.is_empty() { 0 } else { 50 }],
            boosted: String::new(),
            now,
        }),
        status,
        // 1500 boss points unlock the second slot.
        unlocked: 0b11,
        bonus: 50,
        points: 1500,
        remove_fee: fee,
        ready_at_ms: ready,
        bosses: [BOSSES[0].0.to_owned(), second.to_owned()],
    };
    client
        .outbox
        .bevy_bosstiary_result(&accepted(reply.encode().ok_or("slots")?));
    Ok(())
}

/// `boss_activity_action` of the server answers the lever with this.
fn entry(client: &Client, reply: &BossActivityReply) -> TestResult {
    let bytes = encode_boss_activity_reply(reply).map_err(|error| format!("{error:?}"))?;
    let mut result = accepted(bytes);
    if matches!(reply, BossActivityReply::Refused(_)) {
        result.status = oteryn_session::CommandStatus::Rejected;
    }
    client.outbox.bevy_bosstiary_result(&result);
    Ok(())
}

fn reads(client: &mut Client, what: &str, text: &str) -> TestResult {
    client.wait(what, |app| window_text(app).contains(text))
}

#[test]
fn the_lever_names_the_second_boss_after_it_was_picked() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = open(size)?;
            slots(&client, (0, 0, 0), 1_000, "")?;
            reads(&mut client, "the slots", "Slot 2: Empty")?;
            client.click("the Encounter tab", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &TabButton)>()
                    .iter(world)
                    .find_map(|(entity, tab)| (tab.1 == BossTab::Encounter).then_some(entity))
            })?;
            let [_, (key, name)] = BOSSES;
            let first = format!("Selected boss: {}", BOSSES[0].1);
            reads(&mut client, "the first boss", &first)?;
            press(&mut client, "Next boss", Kind::Boss(false))?;
            let second = format!("Selected boss: {name}");
            reads(&mut client, "the second boss", &second)?;

            let expected = encode_boss_key(key).map_err(|error| format!("{error:?}"))?;
            let lever = Kind::Request(Intent::Enter);
            press(&mut client, "Enter boss room", lever)?;
            assert_eq!(payload(&mut client, 178)?, expected);
            let refusal = "A party member is not on a required entry tile.";
            let refused = BossActivityReply::Refused(BossActivityRefusal::Position);
            entry(&client, &refused)?;
            reads(&mut client, "the refusal", refusal)?;

            press(&mut client, "Enter boss room", lever)?;
            assert_eq!(payload(&mut client, 178)?, expected);
            let entered = BossActivityReply::Accepted {
                handoff: HANDOFF,
                deadline_unix_ms: Some(90_000),
            };
            entry(&client, &entered)?;
            client.wait("the accepted entry", |app| {
                let text = window_text(app);
                text.contains("Boss entry accepted. Deadline: 90000")
                    && text.contains(&second)
                    && !text.contains(refusal)
            })?;
        }
        Ok(())
    })
}

#[test]
fn the_boss_of_slot_two_leaves_only_after_the_confirmation() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = open(size)?;
            let [(_, first), (key, second)] = BOSSES;
            // The third removal of a day costs 100000 gold and the fourth 400000.
            slots(&client, (0, 100_000, 0), 1_000, key)?;
            reads(&mut client, "the slots", &format!("Slot 2: {second}"))?;
            // The first press marks slot 1 when no slot is marked yet.
            for _ in 0..2 {
                if client.link()?.boss_encounter_panel().fields[1] != "2" {
                    press(&mut client, "Next slot", Kind::Slot)?;
                }
            }
            let marked = format!("> Slot 2: {second}");
            reads(&mut client, "the marked slot", &marked)?;

            let remove = Kind::Request(Intent::SlotRemoveSelected);
            press(&mut client, "Remove slot", remove)?;
            reads(&mut client, "the question", QUESTION)?;
            press(&mut client, "Cancel", Kind::CancelRemove)?;
            client.wait("the question gone", |app| {
                !window_text(app).contains(QUESTION)
            })?;
            // The next slot command is the refresh: the question and Cancel sent nothing.
            press(&mut client, "Refresh", Kind::Request(Intent::SlotsDetailed))?;
            assert_eq!(payload(&mut client, 491)?, [4, 0]);
            slots(&client, (0, 100_000, 0), 2_000, key)?;

            // Without the gold the server changes nothing: status 4.
            press(&mut client, "Remove slot", remove)?;
            reads(&mut client, "the question", QUESTION)?;
            press(&mut client, "Confirm", Kind::ConfirmRemove)?;
            assert_eq!(payload(&mut client, 491)?, [3, 2, 2]);
            slots(&client, (4, 100_000, 0), 3_000, key)?;
            client.wait("the refusal", |app| {
                let text = window_text(app);
                text.contains("Not enough gold.")
                    && text.contains(&marked)
                    && !text.contains(QUESTION)
            })?;

            press(&mut client, "Remove slot", remove)?;
            reads(&mut client, "the question", QUESTION)?;
            press(&mut client, "Confirm", Kind::ConfirmRemove)?;
            assert_eq!(payload(&mut client, 491)?, [3, 2, 2]);
            slots(&client, (0, 400_000, 4_490), 4_000, "")?;
            client.wait("the free slot", |app| {
                let text = window_text(app);
                text.contains("> Slot 2: Empty")
                    && text.contains(&format!("Slot 1: {first}"))
                    && text.contains("Removal fee: 400000 gold")
                    && !text.contains("Not enough gold.")
            })?;
        }
        Ok(())
    })
}
