//! E04: the partner logs out while the other trader accepts. The logout has the partner's items
//! frozen, and the accept waits for it without keeping the listener from the logout itself.
use super::{TestResult, fixture::debug};
use crate::bestiary_postgres_harness::{Harness, id};
use crate::durability::DurabilityRoot;
use crate::durability::channel_batch::SaveSession;
use crate::gameplay_transport::{
    ComposedFreshAdmission,
    channel_journal::{ChannelJournal, Timing},
    connection::{AdmittedSession, FreshAdmissionAuthority as _},
    item_view::ItemKey,
    session_ingress::{CommandAction, SessionCommandStream},
};
use oteryn_protocol_oteryn::{
    player_trade::{Intent, ResultCode},
    world_spatial_entities::EntityRef,
};
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

#[test]
fn player_trade_postgres_accept_lets_a_leaving_partner_go() -> TestResult {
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
        let [trader, partner] = admitted;
        let mut stream = SessionCommandStream::open(Some(&owner.states.command_ingress), &trader)
            .ok_or("command stream")?;
        assert!(matches!(
            stream.begin(1, 1, 0, false),
            Ok(CommandAction::Execute)
        ));
        let offer = Intent::Offer {
            partner: targets[1],
            item: 2,
        };
        let code = owner
            .trade_command(trader, 1, offer, Some(ItemKey::Instance(id(91))))
            .await;
        assert_eq!(code, Some(ResultCode::Offered));
        let frame = oteryn_protocol_oteryn::encode_command_result(
            1,
            1,
            1,
            oteryn_protocol_oteryn::CommandStatus::Accepted,
            &ResultCode::Offered.payload(),
        )?;
        stream
            .terminalize_with(1, &frame, || {
                owner.player_trade_terminalized(trader.game_session_id, 1);
            })
            .ok_or("offer terminalization")?;

        let fence = partner.item_fence.ok_or("item fence")?;
        let journal = Arc::new(ChannelJournal::new(
            true,
            fence.runtime_scope,
            fence.scope_ownership_generation,
            None,
            Timing::default(),
        ));
        owner
            .states
            .journal
            .set(Arc::clone(&journal))
            .map_err(|_| "one list for one Channel")?;
        let soon = tokio::time::Instant::now() + Duration::from_secs(1);
        let leaving = journal
            .commit_first(&[SaveSession::of(&fence)], soon)
            .await
            .map_err(debug)?;

        assert!(matches!(
            stream.begin(2, 1, 1, false),
            Ok(CommandAction::Execute)
        ));
        h.root.await_ready().await.map_err(debug)?;
        let started = tokio::time::Instant::now();
        let accept = DurabilityRoot::with_holder_owner(owner.trade_command(
            trader,
            2,
            Intent::Accept { trade_id: id(120) },
            None,
        ));
        // As the listener does, one task polls both connections.
        let logout = async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let ran_after = started.elapsed();
            drop(leaving);
            ran_after
        };
        let (code, ran_after) = super::fixture::join_two(accept, logout).await;
        assert!(
            ran_after < Duration::from_secs(1),
            "the accept kept the logout waiting for {ran_after:?}"
        );
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{:?} {code:?}",
            started.elapsed()
        );
        assert!(code.is_some());
        Ok(())
    })
}
