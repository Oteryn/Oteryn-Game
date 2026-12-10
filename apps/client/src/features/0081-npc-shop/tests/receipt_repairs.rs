use super::*;
use crate::play::{PlayEvent, PlayLink, tests::tests_audit::wire_admission};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{command_receipt::ReceiptKey, read_frame, write_frame};
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const WORLD: &str = "00000000-0000-7000-8000-000000000014";

fn scenario(test: impl Future<Output = Result<(), Error>> + Send + 'static) -> Result<(), Error> {
    std::thread::Builder::new().stack_size(64 << 20).spawn(move || {
        tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build()?
            .block_on(async { tokio::time::timeout(Duration::from_secs(9), test).await? })
    })?.join().map_err(|_| "receipt scenario panicked")?
}

async fn issued_sale(owner: &str, caps: &[u32])
-> Result<(PlayLink, DuplexStream, tokio::task::JoinHandle<()>, ReceiptKey), Error> {
    let (session, mut peer) = wire_admission(1, caps, None).await?;
    let session = session?;
    let key = session.next_command_receipt_key()?;
    let (link, incoming, outbox) = PlayLink::admitted_play_channel(WORLD, owner);
    outbox.push(vec![lifecycle::catalogue(7)]);
    let task = tokio::spawn(run_session(session, incoming, outbox));
    while !link.npc_shop_panel().selected {
        tokio::task::yield_now().await;
    }
    link.npc_shop_request(Intent::SellAll(npc_shop::NpcShopIntent { offer_index: 0, ..offer() }));
    let frame = read_frame(&mut peer).await?;
    let sale = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(sale.command_type, npc_shop::COMMAND_TYPE_NPC_SHOP);
    assert_eq!(sale.command_id, key.original_command_id.get());
    Ok((link, peer, task, key))
}

async fn readmission(owner: &str, caps: &[u32])
-> Result<(PlayLink, DuplexStream, tokio::task::JoinHandle<()>, u64), Error> {
    let (_link, peer, task, key) = issued_sale(owner, caps).await?;
    drop(peer);
    task.await?;
    let (session, mut peer) = wire_admission(2, caps, None).await?;
    let (link, incoming, outbox) = PlayLink::admitted_play_channel(WORLD, owner);
    let task = tokio::spawn(run_session(session?, incoming, outbox));
    let frame = read_frame(&mut peer).await?;
    let query = wire::decode_wire_envelope(&frame)?.client_command(2)?;
    assert_eq!(npc_shop::decode_receipt_query(query.payload), Some(key));
    Ok((link, peer, task, query.command_id))
}

#[test]
fn refused_logout_preserves_the_inflight_sale_receipt() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, query) =
            readmission("sale-refused-logout", &[3, 6, 21, 81, 745]).await?;
        link.request_logout();
        write_frame(&mut peer, &wire::encode_command_result(
            2, 41, query, CommandStatus::Accepted,
            &npc_shop::ReceiptReply::Sold { units: 3, gold: 36 }.encode(),
        )?).await?;
        let frame = read_frame(&mut peer).await?;
        let logout = wire::decode_wire_envelope(&frame)?.client_command(2)?;
        assert_eq!(logout.command_type, wire::logout::COMMAND_TYPE_LOGOUT_INTENT);
        let refused = wire::logout::encode_logout_result(LogoutResult::Busy).map_err(|e| format!("{e:?}"))?;
        write_frame(&mut peer, &wire::encode_command_result(
            2, 42, logout.command_id, CommandStatus::Rejected, &refused,
        )?).await?;
        tokio::time::timeout(Duration::from_secs(2), async {
            while !matches!(link.poll(), Some(PlayEvent::LogoutRefused(Some(LogoutResult::Busy)))) {
                tokio::task::yield_now().await;
            }
        }).await?;
        assert!(panel_text(&link.npc_shop_panel()).contains("Sold 3 units for 36 gold"));
        drop(peer);
        task.await?;
        Ok(())
    })
}

#[test]
fn truncated_accepted_sale_receipt_closes_the_session() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, query) =
            readmission("sale-truncated", &[3, 6, 81, 745]).await?;
        write_frame(&mut peer, &wire::encode_command_result(
            2, 41, query, CommandStatus::Accepted, &[1],
        )?).await?;
        tokio::time::timeout(Duration::from_millis(500), task).await
            .map_err(|_| "malformed Accepted receipt left the session running")??;
        assert!(std::iter::from_fn(|| link.poll())
            .any(|event| matches!(event, PlayEvent::Ended(oteryn_platform_client::native_login::PublicClass::SessionUnavailable))));
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn force_disconnect_settles_first_write_before_exposing_exit() -> Result<(), Error> {
    scenario(async {
        let (link, _peer, task, _) = issued_sale("sale-force", &[3, 6, 21, 81, 745]).await?;
        link.set_session_task(task.abort_handle());
        link.request_logout();
        let sent = crate::play::mailbox::lock(&link.mailbox).logout_gate().requested_at().ok_or("logout fence")?;
        assert!(link.force_disconnect(sent));
        // Read synchronously, before the single-threaded worker can run its destructor.
        assert!(link.terminal_outcomes().contains("The sale may have completed."));
        assert!(task.await.is_err_and(|error| error.is_cancelled()));
        Ok(())
    })
}

#[cfg(bevy_shell)]
#[test]
fn confirmed_sale_survives_balance_read_failure_at_exit() -> Result<(), Error> {
    scenario(async {
        let (link, mut peer, task, key) = issued_sale("sale-balance", &[3, 6, 81, 148, 272, 745]).await?;
        let sale = npc_shop::encode_npc_shop_result(&npc_shop::NpcShopResult {
            disposition: NpcIntentDisposition::Ok, look_text: String::new(),
            sold_units: 3, total_gold_units: 36,
        }).map_err(|e| format!("{e:?}"))?;
        write_frame(&mut peer, &wire::encode_command_result(
            1, 41, key.original_command_id.get(), CommandStatus::Accepted, &sale,
        )?).await?;
        let frame = read_frame(&mut peer).await?;
        let resources = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_ne!(resources.command_type, npc_shop::COMMAND_TYPE_NPC_SHOP);
        drop(peer);
        task.await?;
        assert!(link.terminal_outcomes().contains("Sold 3 units for 36 gold"));
        Ok(())
    })
}
