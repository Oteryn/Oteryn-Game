//! When the caster of a session is read in the background, and when that read is kept.
use super::caster_reads::{APART, CASTS_WITHIN, RENEW_AFTER};
use super::*;

/// The proof of every session here has seen it, and session 1 is expected to cast.
fn expected() -> OwnerCopies {
    let copies = filled(1);
    copies.expect_casts(session(1));
    copies
}

fn next(copies: &OwnerCopies) -> Option<GameSessionId> {
    copies.next_caster(false).map(|(session, _)| session)
}

/// Lets time pass while the Channel proves itself each second.
async fn pass(copies: &OwnerCopies, time: Duration) {
    for _ in 0..time.as_secs() {
        tokio::time::advance(Duration::from_secs(1)).await;
        prove(copies, vec![stored(1)]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_caster_is_read_after_the_login_and_the_first_proof() {
    let copies = OwnerCopies::default();
    copies.expect_casts(session(1));
    assert_eq!(next(&copies), None, "nothing is proven");
    prove(&copies, vec![stored(1)]);
    let (read, note) = copies.next_caster(false).expect("a read");
    assert_eq!(read, session(1));
    keep_cast_of(&copies, note, 1, Some(true));
    prove(&copies, vec![stored(1)]);
    assert_eq!(casts(&copies, 1), Some(true), "no proof drops it again");
    // A session that never casts is not read.
    let copies = filled(1);
    assert_eq!(next(&copies), None);
}

#[tokio::test(start_paused = true)]
async fn a_read_that_a_write_overtook_is_not_kept() {
    let copies = expected();
    let (_, note) = copies.next_caster(false).expect("a read");
    drop(copies.writing(Whose::Session(session(1)), Part::Commanded));
    keep_cast_of(&copies, note, 1, Some(true));
    assert_eq!(casts(&copies, 1), None);
    assert_eq!(next(&copies), None, "not at once");
    pass(&copies, APART).await;
    let (_, note) = copies.next_caster(false).expect("another read");
    keep_cast_of(&copies, note, 1, Some(true));
    assert_eq!(casts(&copies, 1), Some(true));
}

#[tokio::test(start_paused = true)]
async fn many_drops_are_one_read_and_failed_reads_come_less_often() {
    let copies = expected();
    keep_cast(&copies, 1, Some(true));
    for _ in 0..5 {
        drop(copies.writing(Whose::Session(session(1)), Part::Worn));
        assert_eq!(next(&copies), None);
    }
    pass(&copies, APART).await;
    assert_eq!(next(&copies), Some(session(1)));
    assert_eq!(next(&copies), None, "one read of a session at a time");
    // That read keeps nothing, nor do the ones after it.
    for wait in [1, 2, 4, 8, 8] {
        pass(&copies, Duration::from_secs(wait) - APART).await;
        assert_eq!(next(&copies), None, "{wait}");
        pass(&copies, APART).await;
        assert_eq!(next(&copies), Some(session(1)), "{wait}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_caster_is_read_again_before_it_ends_while_the_session_casts() {
    let copies = expected();
    keep_cast(&copies, 1, Some(true));
    pass(&copies, RENEW_AFTER - APART).await;
    assert_eq!(next(&copies), None);
    pass(&copies, APART).await;
    let (_, note) = copies.next_caster(false).expect("a renewal");
    assert_eq!(
        casts(&copies, 1),
        Some(true),
        "the old one serves meanwhile"
    );
    keep_cast_of(&copies, note, 1, Some(true));
    pass(&copies, RENEW_AFTER - APART).await;
    assert_eq!(casts(&copies, 1), Some(true));

    // The session casts no more.
    pass(&copies, CASTS_WITHIN).await;
    assert_eq!(casts(&copies, 1), None);
    assert_eq!(next(&copies), None);
    copies.expect_casts(session(1));
    assert_eq!(next(&copies), Some(session(1)));
}

#[tokio::test(start_paused = true)]
async fn a_black_skull_is_asked_for_once_after_each_write_of_the_pvp_state() {
    let copies = expected();
    keep_cast(&copies, 1, None);
    pass(&copies, APART).await;
    let (_, note) = copies.next_caster(false).expect("the cast asked for none");
    keep_cast_of(&copies, note, 1, Some(false));
    pass(&copies, APART).await;
    assert_eq!(next(&copies), None, "the answer is known");
    drop(copies.writing(Whose::Session(session(1)), Part::Pvp));
    assert_eq!(next(&copies), Some(session(1)));
}

#[tokio::test(start_paused = true)]
async fn missing_access_facts_are_read_only_where_a_cast_asks_for_them() {
    let copies = expected();
    keep_cast(&copies, 1, Some(true));
    pass(&copies, APART).await;
    assert_eq!(next(&copies), None);
    let (_, note) = copies.next_caster(true).expect("the access facts");
    copies.install_access(note, &access(1, false));
    keep_cast_of(&copies, note, 1, Some(true));
    pass(&copies, APART).await;
    assert!(copies.next_caster(true).is_none());
}

#[tokio::test(start_paused = true)]
async fn a_missing_caster_is_read_before_an_old_one() {
    let copies = expected();
    keep_cast(&copies, 1, Some(true));
    pass(&copies, RENEW_AFTER).await;
    copies.expect_casts(session(2));
    prove(&copies, vec![stored(1), stored(2)]);
    assert_eq!(next(&copies), Some(session(2)));
    assert_eq!(next(&copies), Some(session(1)));
    assert_eq!(next(&copies), None);
}
