use std::sync::atomic::Ordering;

use oteryn_gameplay_economy::player_trade::IDLE_TIMEOUT_MS;
use oteryn_protocol_oteryn::player_trade::{self as trade, Intent, ResultCode};

use super::*;
use crate::durability::DurabilityRoot;

pub(super) async fn inspect_expired_offer(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    offerer: AdmittedSession,
    partner: AdmittedSession,
    target: EntityRef,
) -> TestResult {
    let (mut server_a, mut client_a) = tokio::io::duplex(1 << 20);
    let (mut server_b, mut client_b) = tokio::io::duplex(1 << 20);
    // As the listener does: a connection that holds the spell lane keeps no other one, and not
    // the inspection of this task, from waiting for the holder.
    let serve_a = DurabilityRoot::with_holder_owner(Box::pin(async {
        let end = serve_admitted(&mut server_a, offerer, owner, IDLE_LIVENESS).await;
        let _ = server_a.shutdown().await;
        end
    }));
    let serve_b = DurabilityRoot::with_holder_owner(Box::pin(async {
        let end = serve_admitted(&mut server_b, partner, owner, IDLE_LIVENESS).await;
        let _ = server_b.shutdown().await;
        end
    }));
    let open_offer = async move {
        let stack = backpack_entry(&mut client_a)
            .await?
            .ok_or("offerer's fish handle")?;
        backpack_entry(&mut client_b).await?;
        let offer = trade::encode_intent(Intent::Offer {
            partner: target,
            item: stack.get(),
        })
        .map_err(debug)?;
        let (status, payload) = send_command(
            &mut client_a,
            offerer,
            1,
            trade::COMMAND_TYPE_PLAYER_TRADE_INTENT,
            &offer,
        )
        .await?;
        assert_eq!(
            (status, payload),
            (CommandStatus::Accepted, ResultCode::Offered.payload())
        );

        let inspect = Request::Trade {
            counter: false,
            index: 0,
        };
        let before = owner.inspection_command(offerer, 2, inspect, None).await;
        assert_eq!(before.status, 1, "{before:?}");
        assert_eq!(before.items.len(), 1);
        assert_eq!(before.items[0].count, 3);

        Ok::<_, Box<dyn std::error::Error>>((inspect, client_a, client_b))
    };
    tokio::time::timeout(Duration::from_secs(30), async {
        let mut serving = std::pin::pin!(super::super::fixture::join_two(serve_a, serve_b));
        let (inspect, mut client_a, mut client_b) = tokio::select! {
            opened = open_offer => opened?,
            _ = &mut serving => return Err("trade connection closed before the offer opened".into()),
        };
        // While both sockets are parked, advance the owner's clock without
        // letting the periodic trade refresh cancel the offer for inspection.
        owner.states.test_owner_time.store(
            owner.owner_now().get() + IDLE_TIMEOUT_MS * 1_000 + 1,
            Ordering::Relaxed,
        );
        assert_eq!(
            owner.inspection_command(offerer, 3, inspect, None).await,
            Reply::refused(2),
        );
        client_a.shutdown().await?;
        client_b.shutdown().await?;
        serving.await;
        Ok(())
    }).await?
}

async fn backpack_entry(
    stream: &mut DuplexStream,
) -> TestResult<Option<protocol::item_view::ItemHandle>> {
    let mut handle = None;
    loop {
        let frame = read_frame(stream).await?;
        let envelope = protocol::decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, domains) =
                    protocol::decode_snapshot_chunk(envelope.payload()).map_err(debug)?;
                for domain in domains {
                    if domain.domain_id == protocol::item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory =
                            protocol::item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                        handle = inventory.entries.first().map(|entry| entry.handle);
                    }
                }
            }
            MessageType::SnapshotCommit => return Ok(handle),
            _ => {}
        }
    }
}
