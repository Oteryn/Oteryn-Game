use super::*;

#[test]
fn gap_0593_potion_utterance_replaces_pending_use_feedback() {
    let now = Instant::now();
    let mut state = State::default();
    state.set_feedback("Waiting for server".into(), now);
    apply_utterance(&mut state, PotionUtterance::Restore, now);
    assert_eq!(state.feedback(now).as_deref(), Some("Aaaah..."));
}
