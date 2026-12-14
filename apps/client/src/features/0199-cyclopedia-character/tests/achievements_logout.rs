use super::*;
use crate::play::feature_local_account_achievements::protocol::test_support::{
    Error, character_exchange,
};
use crate::play::mailbox::lock;
use crate::play::mailbox::logout::ExchangeSlot;
use oteryn_client_runtime::cyclopedia_character::CharacterTab;

#[derive(Clone, Copy)]
enum Row {
    A0,
    A1,
    A2,
    F,
    E,
    H1,
    H0,
}

fn page_reply(page: u32, has_more: bool) -> Result<GatedCommandResult, Error> {
    let payload = AchievementPage {
        character: [1; 16],
        name: "Test Hero".into(),
        page: AccountAchievementsResult {
            total_points: 65,
            fact_count: 65,
            page,
            has_more,
            rows: (0..if has_more { 64 } else { 1 })
                .map(|index| AccountAchievementRow {
                    key: format!("oteryn:achievement/a{}", page * 64 + index),
                    name: format!("Award {}", page * 64 + index),
                    description: "Earned in play".into(),
                    grade: 1,
                    points: 1,
                    earned_at: 1,
                    secret: false,
                })
                .collect(),
        },
    }
    .encode()
    .map_err(|_| "encode character achievement result")?;
    Ok(GatedCommandResult {
        command_id: 1,
        server_sequence: 1,
        status: CommandStatus::Accepted,
        payload,
    })
}

fn check(row: Row, continuation: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(
                        std::time::Duration::from_secs(10),
                        check_async(row, continuation),
                    )
                    .await?
                })
        })?
        .join()
        .map_err(|_| "character achievement scenario panicked")?
}

async fn check_async(row: Row, continuation: bool) -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.cyclopedia_character_initialize(true);
    lock(&outbox.0).cyclopedia_character.open = true;
    link.cyclopedia_character_request(Intent::SelectTab(CharacterTab::Achievements));
    assert!(
        outbox.owns_exchange_slot(ExchangeSlot::CharacterAchievements),
        "Cyclopedia caller must reserve the registered achievement request"
    );
    let mut attempt = outbox
        .take_fifo_feature(commands.try_recv()?)
        .ok_or("registered Cyclopedia query")?;
    let gate = lock(&outbox.0).logout_gate();
    if continuation {
        let reply = page_reply(0, true)?;
        let result = character_exchange(gate.clone(), &attempt.command, &attempt.progress, async {
            Ok(reply)
        })
        .await;
        outbox.hold_exchange_reply(attempt.id, result)?;
        outbox.publish_exchange_reply(attempt.id);
        attempt = outbox.next_exchange().ok_or("registered next page")?;
        assert!(outbox.owns_exchange_slot(ExchangeSlot::CharacterAchievements));
    }
    let page = u32::from(continuation);
    assert_eq!(attempt.command.kind, 388);
    assert_eq!(
        u32::from(
            decode_request(&attempt.command.payload)
                .map_err(|_| "decode achievement query")?
                .page
        ),
        page
    );
    assert!(link.cyclopedia_character_panel().request_pending());
    if matches!(row, Row::A0) {
        link.request_logout();
        let reply = character_exchange(gate, &attempt.command, &attempt.progress, async {
            Err(oteryn_session::SessionError::SessionUnusable)
        })
        .await;
        assert!(matches!(
            reply,
            Err(oteryn_session::SessionError::LogoutInterrupted { sent: false })
        ));
        assert!(attempt.progress.command_id().is_none());
        assert!(link.cyclopedia_character_panel().request_pending());
        return Ok(());
    }
    let reply = page_reply(page, false)?;
    let result = character_exchange(gate, &attempt.command, &attempt.progress, async {
        assert!(attempt.progress.command_id().is_some());
        if matches!(row, Row::A1) {
            link.request_logout();
            assert!(link.cyclopedia_character_panel().request_pending());
        }
        Ok(reply)
    })
    .await;
    outbox.hold_exchange_reply(attempt.id, result)?;
    if matches!(row, Row::A2 | Row::F | Row::E | Row::H1) {
        link.request_logout();
    }
    let prior = continuation.then_some(0);
    match row {
        Row::A0 | Row::A1 | Row::A2 => {
            outbox.publish_exchange_reply(attempt.id);
            let panel = link.cyclopedia_character_panel();
            assert!(panel.request_pending());
            assert_eq!(panel.achievements.page.map(|page| page.page), prior);
        }
        Row::F => {
            outbox.logout_refused(None);
            let panel = link.cyclopedia_character_panel();
            assert!(!panel.request_pending());
            assert_eq!(panel.achievements.page.map(|page| page.page), Some(page));
        }
        Row::E | Row::H1 | Row::H0 => {
            if matches!(row, Row::E) {
                outbox.accepted_logout_request();
            } else {
                outbox.reset_unbound_scope();
            }
            let panel = link.cyclopedia_character_panel();
            assert!(!panel.request_pending());
            assert_ne!(panel.achievements.page.map(|page| page.page), Some(page));
        }
    }
    Ok(())
}

macro_rules! rows {
    ($($name:ident: $row:ident, $continuation:expr);+ $(;)?) => {$(
        #[test]
        fn $name() -> Result<(), Error> {
            check(Row::$row, $continuation)
        }
    )+};
}

rows! {
    ach_character_a0_read: A0, false;
    ach_character_a1_read: A1, false;
    ach_character_a2_read: A2, false;
    ach_character_f_read: F, false;
    ach_character_e_read: E, false;
    ach_character_h1_read: H1, false;
    ach_character_h0_read: H0, false;
    ach_character_a0_continuation: A0, true;
    ach_character_a1_continuation: A1, true;
    ach_character_a2_continuation: A2, true;
    ach_character_f_continuation: F, true;
    ach_character_e_continuation: E, true;
    ach_character_h1_continuation: H1, true;
    ach_character_h0_continuation: H0, true;
}
