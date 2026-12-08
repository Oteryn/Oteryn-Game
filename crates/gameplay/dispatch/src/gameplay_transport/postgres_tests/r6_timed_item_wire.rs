//! R6: a committed timed result survives a failed post-result inventory observation.
use super::fixture::{debug, id};
use super::TestResult;
use crate::foundation::{ChannelId, ExactActorRef, GameSessionId, WorldId};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, FreshAdmissionAttempt, FreshAdmissionAuthority, UseCommand,
};
use crate::gameplay_transport::item_view::{ItemViewContinuity, SessionItemView};
use oteryn_protocol_oteryn::timed_item::{
    TimedDisposition, TimedItemResult, decode_timed_item_result, encode_timed_item_result,
};

struct FailedInventoryAfterTimedResult;

impl FreshAdmissionAuthority for FailedInventoryAfterTimedResult {
    fn admit(
        &self,
        _attempt: FreshAdmissionAttempt<'_>,
    ) -> impl Future<Output = Result<AdmittedSession, AdmissionRefusal>> {
        async { Err(AdmissionRefusal::Unavailable) }
    }

    fn timed_item(
        &self,
        _actor: ExactActorRef,
        _command: UseCommand,
        _payload: &[u8],
        _target: Option<crate::gameplay_transport::item_view::ItemKey>,
    ) -> impl Future<Output = Option<Vec<u8>>> {
        async {
            encode_timed_item_result(TimedItemResult {
                disposition: TimedDisposition::Ok,
                revision: 7,
                remaining_ms: Some(10),
                charges: None,
                ..TimedItemResult::refused(TimedDisposition::Rejected)
            })
            .ok()
        }
    }
}

#[test]
fn r6_timed_dispatch_publishes_committed_result_when_inventory_refresh_fails() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(debug)?;
    runtime.block_on(async {
        let world = WorldId::decode(&id(1)).map_err(debug)?;
        let channel = ChannelId::decode(&id(2)).map_err(debug)?;
        let actor = ExactActorRef::transport_fixture(world, channel);
        let session = GameSessionId::decode(&id(3)).map_err(debug)?;
        let mut view = SessionItemView::resume(ItemViewContinuity::default());
        let payload = oteryn_protocol_oteryn::timed_item::encode_timed_item_intent(
            oteryn_protocol_oteryn::timed_item::TimedItemIntent {
                action: oteryn_protocol_oteryn::timed_item::TimedAction::Inspect,
                target: std::num::NonZeroU64::new(1).ok_or("target")?,
                expected_revision: 0,
                npc: None,
            },
        )
        .map_err(debug)?;
        let (result, deltas) = crate::gameplay_transport::timed_item_wire::dispatch(
            &FailedInventoryAfterTimedResult,
            actor,
            UseCommand {
                game_session_id: session,
                command_id: 4,
                item_fence: None,
            },
            &payload,
            Some(&mut view),
            true,
        )
        .await
        .ok_or("committed Inspect result was dropped after inventory read failure")?;
        assert_eq!(
            decode_timed_item_result(&result).map_err(debug)?.disposition,
            TimedDisposition::Ok
        );
        assert!(deltas.is_empty());
        assert!(view.inventory_refresh_pending);
        Ok(())
    })
}
