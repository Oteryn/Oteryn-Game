//! E04: another owner keeps the durability holder longer than the ordinary command window.
//! The offer has read nothing and written nothing yet, so it waits and is then made once.
use super::{TestResult, fixture::debug, house_transfer_fixtures::hold_holder};
use crate::bestiary_postgres_harness::{Harness, id};
use crate::durability::DurabilityRoot;
use crate::gameplay_transport::{
    COMMAND_HOLDER_WINDOW, ComposedFreshAdmission, HOLDER_TICKET_REGISTERED,
    connection::AdmittedSession,
    item_view::ItemKey,
    session_ingress::{CommandAction, SessionCommandStream},
};
use oteryn_protocol_oteryn::{
    player_trade::{Intent, ResultCode},
    world_spatial_entities::EntityRef,
};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

/// The node boot run measured holder waits of 1.8 to 2.9 seconds.
const HELD: Duration = Duration::from_millis(1_800);

#[test]
fn player_trade_postgres_offer_outlasts_a_long_holder_batch() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::player_trade_fixtures::run_client(drive)
}

fn drive<'a>(
    h: &'a Harness,
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: [AdmittedSession; 2],
    targets: [EntityRef; 2],
) -> Pin<Box<dyn Future<Output = TestResult> + 'a>> {
    Box::pin(async move {
        for session in admitted {
            owner.trade_open(session).await.ok_or("open trade owner")?;
        }
        let trader = admitted[0];
        let session = trader.game_session_id;
        let mut stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &trader)
            .ok_or("command stream")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        let trades = async || {
            sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_player_trade_receipts")
                .fetch_one(&h.pool)
                .await
        };

        h.root.await_ready().await.map_err(debug)?;
        let held = hold_holder(&h.root, HELD)?;
        let started = tokio::time::Instant::now();
        let registered = Arc::new(tokio::sync::Notify::new());
        let offer = DurabilityRoot::with_holder_owner(HOLDER_TICKET_REGISTERED.scope(
            Arc::clone(&registered),
            owner.trade_command(
                trader,
                1,
                Intent::Offer {
                    partner: targets[1],
                    item: 2,
                },
                Some(ItemKey::Instance(id(91))),
            ),
        ));
        let mut offer = std::pin::pin!(offer);
        tokio::select! {
            code = &mut offer => {
                return Err(format!("the offer ended while the holder was busy: {code:?}").into());
            }
            () = registered.notified() => {}
        }
        assert!(
            owner.runtime.try_lock().is_ok() && owner.spell_lane.try_observe_read_fence().is_some(),
            "a waiting offer must leave the runtime and the lane to other players"
        );
        assert!(
            !owner.states.player_trades.open(session),
            "a waiting offer must not have changed the trade book"
        );
        let code = offer.await.ok_or("trade offer ended without a result")?;
        held.await?.map_err(debug)?;
        assert_eq!(code, ResultCode::Offered);
        assert!(started.elapsed() >= COMMAND_HOLDER_WINDOW);
        assert!(owner.states.player_trades.open(session));
        assert_eq!(trades().await?, 0, "an offer alone commits no exchange");
        eprintln!(
            "POSTGRES_CASE_COMPLETED trade_offer_long_holder waited={:?}",
            started.elapsed()
        );
        Ok(())
    })
}
