use super::*;
use crate::play::feature_0011_world_interaction::protocol::use_receipts;
use crate::play::feature_local_account_achievements::view::tick;
use crate::play::mailbox::lock;
use crate::play::mailbox::logout::{ExchangeCommand, ExchangeReply, ExchangeSlot, WireExchange};
use oteryn_session::test_support::wire;
use oteryn_session::{CommandStatus, Session, read_frame, write_frame};
use tokio::io::DuplexStream;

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

async fn account_attempt(
    session: &mut Session<DuplexStream>,
    peer: &mut DuplexStream,
    attempt: &WireExchange<ExchangeCommand>,
    page: u32,
    after_write: impl FnOnce(),
    response: &AccountAchievementsResult,
) -> Result<ExchangeReply, Error> {
    assert!(matches!(
        attempt.command,
        ExchangeCommand::AccountAchievements { page: actual, completion: None } if actual == page
    ));
    let (result, server) = tokio::join!(
        session.account_achievements_exchange(page, None, &attempt.progress),
        async {
            let frame = read_frame(peer).await?;
            let request = wire::decode_wire_envelope(&frame)?.client_command(1)?;
            assert_eq!(request.command_type, 10);
            assert_eq!(
                wire::account_achievements::decode_account_achievements_query(request.payload)
                    .map_err(|_| "decode account query")?
                    .page,
                page
            );
            assert_eq!(attempt.progress.command_id(), Some(request.command_id));
            after_write();
            let payload = wire::account_achievements::encode_account_achievements_result(response)
                .map_err(|_| "encode achievement reply")?;
            let reply = wire::encode_command_result(
                1,
                41,
                request.command_id,
                CommandStatus::Accepted,
                &payload,
            )?;
            write_frame(peer, &reply).await?;
            Ok::<_, Error>(())
        }
    );
    server?;
    let (command_id, response) = result?;
    Ok(ExchangeReply::AccountAchievements {
        command_id,
        response,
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
                    tokio::time::timeout(Duration::from_secs(10), check_async(row, continuation))
                        .await
                        .map_err(|_| "account logout exchange timed out")?
                })
        })?
        .join()
        .map_err(|_| "account logout exchange panicked")?
}

async fn check_async(row: Row, continuation: bool) -> Result<(), Error> {
    let (link, mut commands, outbox) = play_channel();
    outbox.achievements_initialize();
    let page = u32::from(continuation);
    if continuation {
        let mut mailbox = lock(&link.mailbox);
        let panel = &mut mailbox.achievements;
        panel.open = true;
        panel.catalog.enabled = true;
        oteryn_client_ui::account_achievements::request(panel, Intent::Refresh);
        oteryn_client_ui::account_achievements::apply_result(
            panel,
            &Response::Page(AccountAchievementsResult {
                page: 0,
                fact_count: 65,
                total_points: 65,
                has_more: true,
                rows: (0..64)
                    .map(|i| AccountAchievementRow {
                        key: format!("oteryn:achievement/a{i}"),
                        name: format!("Award {i}"),
                        description: "Earned in play".into(),
                        grade: 1,
                        points: 1,
                        earned_at: 1,
                        secret: false,
                    })
                    .collect(),
            }),
        );
        tick(&mut mailbox, &link.commands);
    } else {
        link.achievements_request(Intent::Refresh);
    }
    assert!(
        outbox.owns_exchange_slot(ExchangeSlot::AccountAchievements),
        "account caller must own its pending page through the exchange registry"
    );
    let crate::combat_input::PlayCommand::RegisteredExchange { epoch, serial } =
        commands.try_recv()?
    else {
        return Err("account query did not queue a marker".into());
    };
    let attempt = outbox
        .take_ordered_exchange(epoch, serial)
        .ok_or("registered account wire attempt")?;
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, admitted) = tokio::join!(
        use_receipts::admit(client, &[4, 6, 21]),
        use_receipts::admit_peer(&mut peer, &[4, 6, 21]),
    );
    admitted?;
    let mut session = session?;
    session.set_logout_gate(lock(&link.mailbox).logout_gate());
    if matches!(row, Row::A0) {
        link.request_logout();
        assert!(matches!(
            session
                .account_achievements_exchange(page, None, &attempt.progress)
                .await,
            Err(SessionError::LogoutInterrupted { sent: false })
        ));
        assert_eq!(attempt.progress.command_id(), None);
        assert_eq!(link.achievements_panel().pending, Some(page));
        return Ok(());
    }

    let response = AccountAchievementsResult {
        page,
        fact_count: page * 65,
        total_points: page * 65,
        has_more: false,
        rows: continuation
            .then(|| AccountAchievementRow {
                key: "oteryn:achievement/a64".into(),
                name: "Last award".into(),
                description: "Earned in play".into(),
                grade: 1,
                points: 1,
                earned_at: 1,
                secret: false,
            })
            .into_iter()
            .collect(),
    };
    let reply = account_attempt(
        &mut session,
        &mut peer,
        &attempt,
        page,
        || {
            if matches!(row, Row::A1) {
                link.request_logout();
                assert_eq!(link.achievements_panel().pending, Some(page));
            }
        },
        &response,
    )
    .await?;
    outbox.hold_registered_reply(attempt.id, Ok(reply))?;
    if matches!(row, Row::A2 | Row::F | Row::E | Row::H1) {
        link.request_logout();
    }
    let prior_page = continuation.then_some(0);
    match row {
        Row::A0 | Row::A1 | Row::A2 => {
            outbox.publish_exchange_reply(attempt.id);
            assert_eq!(link.achievements_panel().pending, Some(page));
            assert_eq!(
                link.achievements_panel().page.map(|page| page.page),
                prior_page
            );
        }
        Row::F => {
            outbox.logout_refused(None);
            let panel = link.achievements_panel();
            assert_eq!(panel.pending, None);
            assert_eq!(panel.page, Some(response));
            assert!(outbox.next_registered_exchange().is_none());
        }
        Row::E => {
            outbox.accepted_logout_request();
            assert!(link.logout_pending());
            assert_eq!(link.achievements_panel().pending, None);
            assert!(link.achievements_panel().page.is_none());
            assert!(outbox.next_registered_exchange().is_none());
        }
        Row::H1 | Row::H0 => {
            outbox.reset_unbound_scope();
            let panel = link.achievements_panel();
            assert!(!link.logout_pending());
            assert_eq!(panel.pending, None);
            assert_eq!(panel.page.map(|page| page.page), prior_page);
            assert!(!panel.catalog.collecting);
            assert!(outbox.next_registered_exchange().is_none());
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
    a0_account_read_has_no_first_write_after_logout: A0, false;
    a0_account_continuation_has_no_first_write_after_logout: A0, true;
    a1_account_read_drains_without_publishing: A1, false;
    a1_account_continuation_drains_without_publishing: A1, true;
    a2_account_read_holds_its_decoded_reply: A2, false;
    a2_account_continuation_holds_its_decoded_reply: A2, true;
    f_account_read_publishes_after_refusal: F, false;
    f_account_continuation_publishes_after_refusal: F, true;
    e_account_read_retires_after_acceptance: E, false;
    e_account_continuation_retires_after_acceptance: E, true;
    h1_account_read_retires_at_pending_logout_handoff: H1, false;
    h1_account_continuation_retires_at_pending_logout_handoff: H1, true;
    h0_account_read_retires_at_open_gate_handoff: H0, false;
    h0_account_continuation_retires_at_open_gate_handoff: H0, true;
}
