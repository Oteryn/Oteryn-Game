use crate::play::play_channel;
use oteryn_session::{AppliedDelta, SessionEvent, analyser_transport::AnalyserFact};

fn loot(sequence: u64, gold: u64) -> SessionEvent {
    SessionEvent::AnalyserFacts(AppliedDelta {
        server_sequence: sequence,
        base_revision: sequence - 1,
        new_revision: sequence,
        value: vec![AnalyserFact::KillLoot {
            race: None,
            corpse_items: vec![],
            gold,
        }],
    })
}

#[test]
fn loot_tracker_reentry_discards_facts_for_retired_mailbox() {
    // audit row L11-102
    let (retired, _, old) = play_channel();
    old.analyser_initialize(true);
    old.push(vec![loot(1, 25)]);
    assert_eq!(retired.analyser_panel().gold, 25);
    old.logged_out();

    let (reconnected, _, fresh) = play_channel();
    fresh.analyser_initialize(true);
    fresh.push(vec![loot(1, 40)]);
    old.push(vec![loot(2, 90)]);
    assert_eq!(retired.analyser_panel().gold, 0);
    assert_eq!(reconnected.analyser_panel().gold, 40);
}
