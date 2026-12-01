use crate::{
    combat_input::PlayCommand,
    play::{Outbox, PlayLink, mailbox::lock, play_channel},
};
use oteryn_client_ui::analyser::tracking::{MAX_RECENT, MAX_TRACKED};
use oteryn_session::{
    AppliedDelta, CommandStatus, GatedCommandResult, SessionEvent,
    analyser_catalogue::{ItemInfo, MAX_ITEMS, decode_request, encode_reply},
    analyser_transport::{AnalyserFact, AnalyserItemCount},
};
use std::num::{NonZeroU16, NonZeroU32};
use tokio::sync::mpsc::UnboundedReceiver;

const FORMER_DEFERRED_LIMIT: usize = 16_384;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn item(id: u32) -> AnalyserItemCount {
    AnalyserItemCount {
        item_type: NonZeroU32::new(id).unwrap_or(NonZeroU32::MIN),
        count: NonZeroU16::MIN,
    }
}

fn corpse(ids: impl IntoIterator<Item = u32>, race: u32) -> AnalyserFact {
    AnalyserFact::KillLoot {
        race: NonZeroU32::new(race),
        corpse_items: ids.into_iter().map(item).collect(),
        gold: 0,
    }
}

fn deliver(outbox: &Outbox, facts: Vec<AnalyserFact>) {
    for batch in facts.chunks(oteryn_protocol_oteryn::analyser::MAX_ANALYSER_BATCH_FACTS) {
        outbox.push(vec![SessionEvent::AnalyserFacts(AppliedDelta {
            server_sequence: 1,
            base_revision: 0,
            new_revision: 1,
            value: batch.to_vec(),
        })]);
    }
}

fn requested(
    link: &PlayLink,
    commands: &mut UnboundedReceiver<PlayCommand>,
) -> Result<Vec<u32>, Box<dyn std::error::Error>> {
    link.analyser_resolve_items();
    let PlayCommand::Feature(command) = commands.try_recv()? else {
        return Err("expected item query".into());
    };
    Ok(decode_request(&command.payload)?)
}

fn reply(outbox: &Outbox, ids: &[u32], worth: impl Fn(u32) -> u64) -> TestResult {
    let rows = ids
        .iter()
        .map(|&item_type| ItemInfo {
            item_type,
            name: format!("Coin {item_type}"),
            coin_worth: worth(item_type),
        })
        .collect::<Vec<_>>();
    outbox.analyser_catalogue_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Accepted,
        payload: encode_reply(&rows)?,
    });
    Ok(())
}

fn leave_one_slot(outbox: &Outbox) {
    let mut mailbox = lock(&outbox.0);
    for item_type in (10_000..).take(MAX_TRACKED - 1) {
        mailbox.analyser.loot_tracked.insert(item_type);
        mailbox.analyser.item_info.insert(item_type, ItemInfo {
            item_type,
            name: format!("Tracked item {item_type}"),
            coin_worth: 0,
        });
    }
}

#[test]
fn catalogue_mailbox_gives_the_last_slot_to_the_older_receipt_across_pages() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&outbox);
    // Start an unrelated page before either qualifying receipt arrives.
    let low = 1;
    let high = MAX_ITEMS as u32 + 1;
    deliver(&outbox, (1..high).map(|id| AnalyserFact::SupplyUsed(item(id))).collect());
    assert_eq!(requested(&link, &mut commands)?, (1..high).collect::<Vec<_>>());

    link.analyser_auto_value("100");
    deliver(&outbox, vec![corpse([high], 41)]);
    deliver(&outbox, vec![corpse([2], 43); MAX_RECENT]);
    deliver(&outbox, vec![corpse([low], 42)]);
    reply(&outbox, &(1..high).collect::<Vec<_>>(), |id| if id == low { 100 } else { 1 })?;
    let panel = link.analyser_panel();
    assert_eq!(panel.tracked_loot_receipts, 0);
    assert!(!panel.loot_tracked.contains(&low));
    assert_eq!(requested(&link, &mut commands)?, [high]);
    reply(&outbox, &[high], |_| 100)?;

    let panel = link.analyser_panel();
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert!(panel.loot_tracked.contains(&high));
    assert!(!panel.loot_tracked.contains(&low));
    assert_eq!(panel.pending_drop_alerts.front().and_then(|alert| alert.race), NonZeroU32::new(41));
    Ok(())
}

#[test]
fn catalogue_mailbox_keeps_emitted_item_order_after_recent_history_eviction() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&outbox);
    link.analyser_auto_value("1");
    deliver(&outbox, vec![corpse([3035, 3031, 3035], 12)]);
    link.analyser_auto_value("101");
    deliver(&outbox, vec![corpse([3031], 2); MAX_RECENT]);

    let ids = requested(&link, &mut commands)?;
    assert_eq!(ids, [3031, 3035]);
    reply(&outbox, &ids, |id| if id == 3035 { 100 } else { 1 })?;
    let panel = link.analyser_panel();
    assert!(panel.loot_tracked.contains(&3035));
    assert!(!panel.loot_tracked.contains(&3031));
    assert_eq!(panel.tracked_loot_receipts, 1);
    let alerts: Vec<_> = panel.pending_drop_alerts.iter().map(|alert| (alert.item, alert.race)).collect();
    assert_eq!(alerts, [(3035, NonZeroU32::new(12)); 2]);
    Ok(())
}

#[test]
fn catalogue_mailbox_preserves_partial_head_across_large_backlog() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    deliver(&outbox, vec![AnalyserFact::SupplyUsed(item(1))]);
    assert_eq!(requested(&link, &mut commands)?, [1]);

    link.analyser_auto_value("101");
    let receipt = |index| corpse([1, 2], 41 + (index % 2) as u32);
    deliver(&outbox, (0..FORMER_DEFERRED_LIMIT).map(receipt).collect());
    {
        let panel = link.analyser_panel();
        assert_eq!(panel.pending_drop_groups.len(), FORMER_DEFERRED_LIMIT);
    }
    reply(&outbox, &[1], |_| 1)?;
    assert_eq!(link.analyser_panel().pending_drop_groups.len(), FORMER_DEFERRED_LIMIT);

    for added in 1..=16 {
        deliver(&outbox, vec![receipt(added)]);
        let panel = link.analyser_panel();
        assert_eq!(panel.pending_drop_groups.len(), FORMER_DEFERRED_LIMIT + added);
        assert_eq!(panel.tracked_loot_receipts, 0);
    }
    assert_eq!(requested(&link, &mut commands)?, [2]);
    reply(&outbox, &[2], |_| 100)?;
    let panel = link.analyser_panel();
    assert!(panel.pending_drop_groups.is_empty());
    assert_eq!(panel.tracked_loot_receipts, 0);
    Ok(())
}

#[test]
fn catalogue_mailbox_gives_the_last_slot_to_the_oldest_qualifying_receipt() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&outbox);
    link.analyser_auto_value("100");
    // Put the first qualifying receipt at the former eviction position (15,360).
    let earlier = FORMER_DEFERRED_LIMIT - MAX_RECENT;
    deliver(&outbox, vec![corpse([3031], 9); earlier - 1]);
    deliver(&outbox, vec![corpse([3030], 7)]);
    deliver(&outbox, vec![corpse([3031], 9); MAX_RECENT]);
    deliver(&outbox, vec![corpse([3035], 8)]);

    let ids = requested(&link, &mut commands)?;
    assert_eq!(ids, [3030, 3031, 3035]);
    reply(&outbox, &ids, |id| if id == 3031 { 1 } else { 100 })?;
    let panel = link.analyser_panel();
    assert!(panel.loot_tracked.contains(&3030));
    assert!(!panel.loot_tracked.contains(&3035));
    assert!(!panel.loot_tracked.contains(&3031));
    assert_eq!(panel.tracked_loot_receipts, 1);
    let alerts: Vec<_> = panel
        .pending_drop_alerts
        .iter()
        .map(|alert| (alert.item, alert.race))
        .collect();
    assert_eq!(alerts, [(3030, NonZeroU32::new(7))]);
    assert_eq!(panel.loot_items, (earlier + MAX_RECENT + 1) as u64);
    Ok(())
}

#[test]
fn catalogue_mailbox_preserves_nonconsecutive_receipts_after_threshold_input() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    for (threshold, race) in [("101", 1), ("100", 2), ("101", 1)] {
        link.analyser_auto_value(threshold);
        deliver(&outbox, vec![corpse([3035], race)]);
    }
    deliver(&outbox, vec![corpse([3031], 3); MAX_RECENT]);
    let ids = requested(&link, &mut commands)?;
    reply(&outbox, &ids, |id| if id == 3035 { 100 } else { 1 })?;
    let panel = link.analyser_panel();
    assert_eq!(panel.tracked_loot_receipts, 2);
    assert_eq!(
        panel.pending_drop_alerts.iter().filter_map(|alert| alert.race.map(NonZeroU32::get)).collect::<Vec<_>>(),
        [2, 1]
    );
    Ok(())
}

#[test]
fn catalogue_mailbox_counts_the_retained_sea_serpent_after_fifo_overflow() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&outbox);
    link.analyser_auto_value("101");
    deliver(
        &outbox,
        (0..FORMER_DEFERRED_LIMIT)
            .map(|index| corpse([3031], 1 + (index % 2) as u32))
            .collect(),
    );
    link.analyser_auto_value("1");
    deliver(&outbox, vec![corpse([3035, 3031], 12)]);
    link.analyser_auto_value("101");
    deliver(&outbox, vec![corpse([3031], 2); MAX_RECENT]);
    assert_eq!(
        link.analyser_panel().pending_drop_groups.len(),
        FORMER_DEFERRED_LIMIT + MAX_RECENT + 1
    );

    let ids = requested(&link, &mut commands)?;
    assert_eq!(ids, [3031, 3035]);
    reply(&outbox, &ids, |id| if id == 3035 { 100 } else { 1 })?;
    let panel = link.analyser_panel();
    assert!(panel.loot_tracked.contains(&3035));
    assert!(!panel.loot_tracked.contains(&3031));
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(
        panel.pending_drop_alerts.front().and_then(|alert| alert.race),
        NonZeroU32::new(12)
    );
    Ok(())
}

#[test]
fn catalogue_mailbox_resolves_attributed_drop_after_large_backlog() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&outbox);
    link.analyser_auto_value("100");
    deliver(&outbox, vec![corpse([3031], 42); FORMER_DEFERRED_LIMIT]);
    outbox.push(vec![SessionEvent::AnalyserAttributedFacts(AppliedDelta {
        server_sequence: 2,
        base_revision: 1,
        new_revision: 2,
        value: vec![oteryn_protocol_oteryn::analyser::AttributedFact {
            attacker: None,
            fact: corpse([3035], 43),
        }],
    })]);

    let ids = requested(&link, &mut commands)?;
    assert_eq!(ids, [3031, 3035]);
    reply(&outbox, &ids, |id| if id == 3035 { 100 } else { 1 })?;
    let panel = link.analyser_panel();
    assert!(panel.loot_tracked.contains(&3035));
    assert_eq!(panel.tracked_loot_receipts, 1);
    assert_eq!(
        panel.pending_drop_alerts.front().map(|alert| (alert.item, alert.race)),
        Some((3035, NonZeroU32::new(43)))
    );
    Ok(())
}

#[test]
fn tracked_drop_alerts_bypass_unavailable_catalogue_and_saturated_fifo() -> TestResult {
    let (link, mut commands, outbox) = play_channel();
    outbox.analyser_initialize(true);
    leave_one_slot(&outbox);
    link.analyser_auto_value("100");
    deliver(&outbox, vec![corpse([1], 41)]);
    assert_eq!(requested(&link, &mut commands)?, [1]);
    outbox.analyser_catalogue_result(&GatedCommandResult {
        command_id: 1,
        server_sequence: 2,
        status: CommandStatus::Rejected,
        payload: vec![],
    });
    deliver(&outbox, vec![corpse([1], 41); FORMER_DEFERRED_LIMIT]);
    deliver(&outbox, vec![corpse([1, 10_000], 42)]);
    outbox.push(vec![SessionEvent::AnalyserAttributedFacts(AppliedDelta {
        server_sequence: 3,
        base_revision: 1,
        new_revision: 2,
        value: vec![oteryn_protocol_oteryn::analyser::AttributedFact {
            attacker: None,
            fact: corpse([10_001], 43),
        }],
    })]);
    let panel = link.analyser_panel();
    assert_eq!(panel.tracked_loot_receipts, 2);
    let alerts: Vec<_> = panel.pending_drop_alerts.iter().map(|alert| alert.item).collect();
    assert_eq!(alerts, [10_000, 10_001]);
    assert_eq!(panel.pending_drop_groups.len(), FORMER_DEFERRED_LIMIT + 2);
    Ok(())
}
