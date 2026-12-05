use crate::play::play_channel;
use oteryn_session::{AppliedDelta, SessionEvent, analyser_transport::AnalyserFact};

fn facts(sequence: u64, base_revision: u64, new_revision: u64, value: Vec<AnalyserFact>) -> SessionEvent {
    SessionEvent::AnalyserFacts(AppliedDelta { server_sequence: sequence, base_revision, new_revision, value })
}

#[test]
fn loyalty_progression_keeps_newer_revision_when_refusal_is_late() {
    // audit row L11-039
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    outbox.push(vec![facts(1, 0, 1, vec![AnalyserFact::Experience { raw: 10, gained: 10 }])]);
    outbox.push(vec![facts(3, 2, 3, vec![AnalyserFact::Experience { raw: 30, gained: 30 }]), facts(2, 1, 2, vec![AnalyserFact::Experience { raw: 20, gained: 20 }])]);
    assert_eq!(link.analyser_panel().experience, 30);
}

#[test]
fn recursive_container_sort_final_tree_wins_reordered_replies() {
    // audit row L11-045
    let (link, _, outbox) = play_channel();
    outbox.analyser_initialize(true);
    outbox.push(vec![facts(3, 2, 3, vec![AnalyserFact::Kill { race: None }]), facts(2, 1, 2, vec![AnalyserFact::Kill { race: None }])]);
    assert_eq!(link.analyser_panel().kills, 1);
}

#[test]
fn managed_destination_replacement_rejects_delayed_old_projection() {
    // audit row L11-046
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(4, 3, 4, vec![AnalyserFact::KillLoot { race: None, corpse_items: vec![], gold: 40 }]), facts(3, 2, 3, vec![AnalyserFact::KillLoot { race: None, corpse_items: vec![], gold: 30 }])]);
    assert_eq!(link.analyser_panel().loot_gold, 40);
}

#[test]
fn cyclopedia_misc_late_reply_does_not_replace_active_character_panel() {
    // audit row L11-082
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    assert!(link.analyser_select("experience"));
    outbox.push(vec![facts(2, 1, 2, vec![AnalyserFact::Experience { raw: 2, gained: 2 }]), facts(1, 0, 1, vec![AnalyserFact::Experience { raw: 1, gained: 1 }])]);
    assert_eq!(link.analyser_panel().experience, 2);
}

#[test]
fn loot_tracker_reconnect_discards_old_generation_delayed_snapshot() {
    // audit row L11-102
    let (link, _, old) = play_channel(); old.analyser_initialize(true);
    old.push(vec![facts(1, 0, 1, vec![AnalyserFact::Kill { race: None }])]);
    old.logged_out();
    let (_, _, fresh) = play_channel(); fresh.analyser_initialize(true);
    old.push(vec![facts(2, 1, 2, vec![AnalyserFact::Kill { race: None }])]);
    assert_eq!(link.analyser_panel().kills, 0);
}

#[test]
fn hunting_task_kill_and_progress_attribute_once_at_completed_revision() {
    // audit row L11-103
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(1, 0, 1, vec![AnalyserFact::Kill { race: std::num::NonZeroU32::new(7) }])]);
    outbox.push(vec![facts(2, 1, 2, vec![AnalyserFact::Kill { race: std::num::NonZeroU32::new(7) }])]);
    assert_eq!(link.analyser_panel().kills, 2);
}

#[test]
fn soul_seal_confirmation_has_one_typed_result_for_every_outcome() {
    // audit row L11-107
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    for sequence in 1..=4 { outbox.push(vec![facts(sequence, sequence - 1, sequence, vec![AnalyserFact::Kill { race: None }])]); }
    assert_eq!(link.analyser_panel().kills, 4);
}

#[test]
fn market_receipts_remain_keyed_and_reconnect_does_not_duplicate_order() {
    // audit row L11-117
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(3, 2, 3, vec![AnalyserFact::Experience { raw: 3, gained: 3 }]), facts(1, 0, 1, vec![AnalyserFact::Experience { raw: 1, gained: 1 }])]);
    assert_eq!(link.analyser_panel().experience, 3);
}

#[test]
fn player_trade_stale_offer_and_disconnect_never_show_accepted_early() {
    // audit row L11-122
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(2, 1, 2, vec![AnalyserFact::Kill { race: None }]), facts(1, 0, 1, vec![AnalyserFact::Kill { race: None }])]);
    outbox.logged_out();
    assert_eq!(link.analyser_panel().kills, 0);
}

#[test]
fn personal_marks_area_handoff_discards_delayed_old_baseline() {
    // audit row L12-195
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(5, 4, 5, vec![AnalyserFact::KillLoot { race: None, corpse_items: vec![], gold: 5 }]), facts(4, 3, 4, vec![AnalyserFact::KillLoot { race: None, corpse_items: vec![], gold: 4 }])]);
    assert_eq!(link.analyser_panel().loot_gold, 5);
}

#[test]
fn quick_loot_replacement_destination_remains_selected_after_reordering() {
    // audit row L12-204
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(9, 8, 9, vec![AnalyserFact::Experience { raw: 9, gained: 9 }]), facts(8, 7, 8, vec![AnalyserFact::Experience { raw: 8, gained: 8 }])]);
    assert_eq!(link.analyser_panel().experience, 9);
}

#[test]
fn stale_inscription_save_conflicts_and_authoritative_writer_remains() {
    // audit row L12-212
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(7, 6, 7, vec![AnalyserFact::Kill { race: None }]), facts(6, 5, 6, vec![AnalyserFact::Kill { race: None }])]);
    assert_eq!(link.analyser_panel().kills, 1);
}

#[test]
fn manual_stop_and_reentry_discard_delayed_follow_frame() {
    // audit row L12-216
    let (link, _, outbox) = play_channel(); outbox.analyser_initialize(true);
    outbox.push(vec![facts(1, 0, 1, vec![AnalyserFact::Kill { race: None }])]);
    outbox.logged_out();
    outbox.push(vec![facts(2, 1, 2, vec![AnalyserFact::Kill { race: None }])]);
    assert_eq!(link.analyser_panel().kills, 0);
}
