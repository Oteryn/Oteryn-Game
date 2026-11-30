use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayLink, mailbox::lock, play_channel},
};
use oteryn_client_ui::analyser::tracking::{MAX_RECENT, MAX_TRACKED};
use oteryn_session::{
    AppliedDelta, CommandStatus, GatedCommandResult, SessionEvent,
    analyser_catalogue::{ItemInfo, decode_request, encode_reply},
    analyser_transport::{AnalyserFact, AnalyserItemCount},
};
use std::num::{NonZeroU16, NonZeroU32};

const GOLD: (u32, &str, u64) = (3031, "Gold coin", 1);
const PLATINUM: (u32, &str, u64) = (3035, "Platinum coin", 100);
const CRYSTAL: (u32, &str, u64) = (3043, "Crystal coin", 10_000);

fn identity((item_type, name, coin_worth): (u32, &str, u64)) -> ItemInfo {
    ItemInfo {
        item_type,
        name: name.into(),
        coin_worth,
    }
}

fn drop(race: u32, coins: &[(u32, &str, u64)]) -> Result<AnalyserFact, &'static str> {
    Ok(AnalyserFact::KillLoot {
        race: NonZeroU32::new(race),
        corpse_items: coins
            .iter()
            .map(|&(item, _, _)| {
                Ok::<_, &'static str>(AnalyserItemCount {
                    item_type: NonZeroU32::new(item).ok_or("coin item type")?,
                    count: NonZeroU16::MIN,
                })
            })
            .collect::<Result<_, _>>()?,
        gold: coins.iter().map(|&(_, _, worth)| worth).sum(),
    })
}

fn receive(outbox: &Outbox, value: Vec<AnalyserFact>, revision: u64) {
    outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: revision + 1,
        base_revision: revision - 1,
        new_revision: revision,
        value,
    })]);
}

fn leave_one_slot(link: &PlayLink) {
    let mut mailbox = lock(&link.mailbox);
    for id in 4000..4000 + (MAX_TRACKED as u32 - 1) {
        mailbox
            .analyser
            .item_info
            .insert(id, identity((id, "Tracked item", 0)));
        assert!(oteryn_client_ui::analyser::tracking::select_confirmed(
            &mut mailbox.analyser,
            id,
            true,
        ));
    }
}

fn resolve(
    link: &PlayLink,
    outbox: &Outbox,
    commands: &mut tokio::sync::mpsc::UnboundedReceiver<PlayCommand>,
    page: &[(u32, &str, u64)],
    sequence: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    link.analyser_resolve_items();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected catalogue command".into());
    };
    assert_eq!(
        decode_request(&command.payload)?,
        page.iter().map(|row| row.0).collect::<Vec<_>>()
    );
    outbox.analyser_result(
        &command,
        &GatedCommandResult {
            command_id: sequence,
            server_sequence: sequence,
            status: CommandStatus::Accepted,
            payload: encode_reply(&page.iter().copied().map(identity).collect::<Vec<_>>())?,
        },
    );
    Ok(())
}

#[test]
fn older_overflow_receipt_wins_last_slot_across_catalogue_pages()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&link);
    link.analyser_auto_value("1");
    let mut facts = vec![drop(1, &[PLATINUM])?, drop(2, &[GOLD])?];
    let mut first_page: Vec<_> = (1..=15).map(|id| (id, "Unvalued loot", 0)).collect();
    facts.extend(vec![drop(3, &first_page)?; MAX_RECENT - 1]);
    receive(&outbox, facts, 1);
    first_page.push(GOLD);

    resolve(&link, &outbox, &mut commands, &first_page, 3)?;
    let waiting = link.analyser_panel();
    resolve(&link, &outbox, &mut commands, &[PLATINUM], 4)?;

    let panel = link.analyser_panel();
    assert_eq!(panel.auto_tracked, [PLATINUM.0].into());
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(
        link.take_tracked_drop_alert().as_deref(),
        Some("Tracked drop: Platinum coin from Creature race #1")
    );
    assert!(waiting.item_info.contains_key(&GOLD.0));
    assert_eq!(waiting.loot_tracked.len(), MAX_TRACKED - 1);
    assert_eq!(waiting.tracked_loot_receipts, 0);
    Ok(())
}

#[test]
fn bulk_replay_drains_oldest_platinum_and_all_128_crystal_alerts()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    link.analyser_auto_value("100");
    let mut facts = vec![drop(1, &[PLATINUM])?];
    facts.extend(vec![drop(2, &[CRYSTAL])?; 128]);
    facts.extend(vec![drop(3, &[GOLD])?; MAX_RECENT - 128]);
    receive(&outbox, facts, 1);
    resolve(&link, &outbox, &mut commands, &[GOLD, PLATINUM, CRYSTAL], 3)?;
    assert_eq!(link.analyser_panel().tracked_loot_receipts, 129);

    let first = link.take_tracked_drop_alert().ok_or("first alert batch")?;
    assert_eq!(
        first.lines().next(),
        Some("Tracked drop: Platinum coin from Creature race #1")
    );
    assert!(first.lines().count() <= MAX_TRACKED);
    let second = link.take_tracked_drop_alert().ok_or("second alert batch")?;
    assert!(second.lines().count() <= MAX_TRACKED);
    let crystal = "Tracked drop: Crystal coin from Creature race #2";
    assert_eq!(
        first
            .lines()
            .skip(1)
            .chain(second.lines())
            .collect::<Vec<_>>(),
        vec![crystal; 128]
    );
    assert!(link.take_tracked_drop_alert().is_none());
    Ok(())
}

#[test]
fn alternating_thresholds_replay_three_platinum_overflow_receipts_in_order()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    for (revision, threshold, race) in [(1, "101", 1), (2, "100", 2), (3, "101", 1)] {
        link.analyser_auto_value(threshold);
        receive(&outbox, vec![drop(race, &[PLATINUM])?], revision);
    }
    receive(&outbox, vec![drop(3, &[GOLD])?; MAX_RECENT], 4);
    resolve(&link, &outbox, &mut commands, &[GOLD, PLATINUM], 6)?;
    assert_eq!(link.analyser_panel().tracked_loot_receipts, 2);
    assert_eq!(
        link.take_tracked_drop_alert().as_deref(),
        Some(
            "Tracked drop: Platinum coin from Creature race #2\nTracked drop: Platinum coin from Creature race #1"
        )
    );
    Ok(())
}

#[test]
fn overflow_sea_serpent_keeps_platinum_ahead_of_gold_for_the_last_slot()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&link);
    link.analyser_auto_value("1");
    // The Sea Serpent emits platinum before gold even though its item reference sorts later.
    let sea_serpent = 438;
    let mut facts = vec![drop(sea_serpent, &[PLATINUM, GOLD])?];
    facts.extend(vec![drop(1, &[GOLD])?; MAX_RECENT]);
    receive(&outbox, facts, 1);
    resolve(&link, &outbox, &mut commands, &[GOLD, PLATINUM], 3)?;
    let panel = link.analyser_panel();
    assert_eq!(panel.auto_tracked, [PLATINUM.0].into());
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(
        link.take_tracked_drop_alert().as_deref(),
        Some("Tracked drop: Platinum coin from Creature race #438")
    );
    Ok(())
}

#[test]
fn removing_a_pending_item_preserves_interleaved_overflow_receipts()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    assert!(link.analyser_select("loot-tracker"));
    link.analyser_open();
    link.analyser_auto_value("101");
    receive(&outbox, vec![drop(1, &[PLATINUM, CRYSTAL])?], 1);
    link.analyser_auto_value("100");
    receive(&outbox, vec![drop(2, &[PLATINUM])?], 2);
    link.analyser_auto_value("101");
    let mut facts = vec![drop(1, &[PLATINUM])?];
    facts.extend(vec![drop(3, &[GOLD])?; MAX_RECENT]);
    receive(&outbox, facts, 3);
    link.analyser_track_item(&CRYSTAL.0.to_string(), false);

    resolve(&link, &outbox, &mut commands, &[GOLD, PLATINUM, CRYSTAL], 5)?;
    let panel = link.analyser_panel();
    assert_eq!(panel.auto_tracked, [PLATINUM.0].into());
    assert_eq!(panel.tracked_loot_receipts, 2);
    assert_eq!(
        link.take_tracked_drop_alert().as_deref(),
        Some(
            "Tracked drop: Platinum coin from Creature race #2\nTracked drop: Platinum coin from Creature race #1"
        )
    );
    Ok(())
}

#[test]
fn analyser_overflow_limit_preserves_sea_serpent_receipt_and_slot_priority()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&link);
    link.analyser_auto_value("101");
    let gold = [drop(1, &[GOLD])?, drop(2, &[GOLD])?];
    receive(&outbox, gold.into_iter().cycle().take(16_384).collect(), 1);
    link.analyser_auto_value("1");
    receive(&outbox, vec![drop(438, &[PLATINUM, GOLD])?], 2);
    link.analyser_auto_value("101");
    receive(&outbox, vec![drop(1, &[GOLD])?; MAX_RECENT], 3);

    resolve(&link, &outbox, &mut commands, &[GOLD, PLATINUM], 5)?;
    let panel = link.analyser_panel();
    assert_eq!(panel.auto_tracked, [PLATINUM.0].into());
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(
        link.take_tracked_drop_alert().as_deref(),
        Some("Tracked drop: Platinum coin from Creature race #438")
    );
    let report = oteryn_client_ui::analyser::tracking::text(&panel, std::time::Duration::ZERO);
    assert!(report.contains("Deferred tracker receipts omitted at the retention limit: 1"));
    Ok(())
}

#[test]
fn analyser_saturated_replay_keeps_fresh_tracked_loot_alert()
-> Result<(), Box<dyn std::error::Error>> {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    link.analyser_auto_value("100");
    let replay = 16_512;
    receive(&outbox, vec![drop(1, &[PLATINUM])?; replay], 1);
    resolve(&link, &outbox, &mut commands, &[PLATINUM], 3)?;
    receive(&outbox, vec![drop(438, &[PLATINUM])?], 2);
    assert_eq!(
        link.analyser_panel().tracked_loot_receipts,
        replay as u64 + 1
    );

    let expected = "Tracked drop: Platinum coin from Creature race #438";
    let mut fresh = 0;
    let mut deferred = 0;
    while let Some(batch) = link.take_tracked_drop_alert() {
        for line in batch.lines() {
            if line == expected {
                fresh += 1;
            } else {
                assert_eq!(line, "Tracked drop: Platinum coin from Creature race #1");
                deferred += 1;
            }
        }
    }
    assert_eq!(deferred, replay);
    assert_eq!(fresh, 1);
    Ok(())
}
