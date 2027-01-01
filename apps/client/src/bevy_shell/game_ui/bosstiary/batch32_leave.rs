//! Both ways out of a boss room name the picked boss; the server refuses the early one.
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

/// Answers the slot query of the opened window: both slots are free.
fn free_slots(client: &Client) -> TestResult {
    let reply = BossSlotReply {
        details: Some(SlotDetails {
            progress: None,
            base_bonus: 50,
            bonuses: [0, 0],
            boosted: String::new(),
            now: 1_000,
        }),
        status: 0,
        unlocked: 0b11,
        bonus: 50,
        points: 1500,
        remove_fee: 0,
        ready_at_ms: 0,
        bosses: [String::new(), String::new()],
    };
    client
        .outbox
        .bevy_bosstiary_result(&accepted(reply.encode().ok_or("slots")?));
    Ok(())
}

/// `boss_activity_action` of the server answers commands 179 and 180 with this.
fn answer(client: &Client, reply: &BossActivityReply) -> TestResult {
    let bytes = encode_boss_activity_reply(reply).map_err(|error| format!("{error:?}"))?;
    let mut result = accepted(bytes);
    if matches!(reply, BossActivityReply::Refused(_)) {
        result.status = oteryn_session::CommandStatus::Rejected;
    }
    client.outbox.bevy_bosstiary_result(&result);
    Ok(())
}

#[test]
fn both_ways_out_name_the_picked_boss_and_show_the_answer() -> TestResult {
    scenario(|| {
        for size in SIZES {
            let mut client = open(size)?;
            free_slots(&client)?;
            client.click("the Encounter tab", |app| {
                let world = app.world_mut();
                world
                    .query::<(Entity, &TabButton)>()
                    .iter(world)
                    .find_map(|(entity, tab)| (tab.1 == BossTab::Encounter).then_some(entity))
            })?;
            let [(_, first), (key, second)] = BOSSES;
            client.wait("the first boss", |app| {
                window_text(app).contains(&format!("Selected boss: {first}"))
            })?;
            press(&mut client, "Next boss", Kind::Boss(false))?;
            client.wait("the second boss", |app| {
                window_text(app).contains(&format!("Selected boss: {second}"))
            })?;
            let expected = encode_boss_key(key).map_err(|error| format!("{error:?}"))?;
            for (button, intent, command, refusal) in [
                (
                    "Leave: defeated",
                    Intent::Defeated,
                    179,
                    "The boss defeat has not been recorded or the exit is still locked.",
                ),
                (
                    "Leave: time out",
                    Intent::Timeout,
                    180,
                    "The boss encounter deadline has not elapsed yet or the encounter has already \
                     ended.",
                ),
            ] {
                press(&mut client, button, Kind::Request(intent))?;
                assert_eq!(payload(&mut client, command)?, expected, "{button}");
                let refused = BossActivityReply::Refused(BossActivityRefusal::NotDue);
                answer(&client, &refused)?;
                client.wait(refusal, |app| window_text(app).contains(refusal))?;

                press(&mut client, button, Kind::Request(intent))?;
                assert_eq!(payload(&mut client, command)?, expected, "{button}");
                let left = BossActivityReply::Accepted {
                    handoff: HANDOFF,
                    deadline_unix_ms: None,
                };
                answer(&client, &left)?;
                client.wait("the accepted way out", |app| {
                    let text = window_text(app);
                    text.contains("Boss return accepted") && !text.contains(refusal)
                })?;
            }
        }
        Ok(())
    })
}
