use super::*;
use crate::durability::{
    DurabilityError,
    character_stash::container::{Request, ResultView},
};
use oteryn_protocol_oteryn::container_batch::{
    COMMAND_TYPE_STASH_CONTAINER, Reply, Request as WireRequest,
};
use std::num::NonZeroU64;

struct ReceiptAuthority {
    error: Cell<Option<DurabilityError>>,
    receipt: Cell<Option<ResultView>>,
}

impl FreshAdmissionAuthority for ReceiptAuthority {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(at(0))
    }

    async fn stash_container(
        &self,
        _: AdmittedSession,
        _: u64,
        request: Request,
    ) -> Result<Option<ResultView>, DurabilityError> {
        assert!(matches!(request, Request::Confirm { quote: None, .. }));
        self.error
            .take()
            .map_or_else(|| Ok(self.receipt.take()), Err)
    }
}

#[test]
fn stash_container_receipt_commit_unknown_without_quote_stays_outstanding()
-> Result<(), Box<dyn Error>> {
    run(async {
        let admitted = positioned()?;
        let payload = WireRequest::Confirm {
            preview: NonZeroU64::MIN,
        }
        .encode();
        let command = oteryn_protocol_oteryn::ClientCommandView {
            command_id: 2,
            command_type: COMMAND_TYPE_STASH_CONTAINER,
            payload: &payload,
        };
        for error in [
            DurabilityError::CommitOutcomeUnknown,
            DurabilityError::CommitTransactionTimeout,
            DurabilityError::Unavailable,
        ] {
            let authority = ReceiptAuthority {
                error: Cell::new(Some(error)),
                receipt: Cell::new(None),
            };
            let result =
                routing::stash_container::route(&authority, admitted, command, None, &mut None)
                    .await;
            assert!(
                result.is_none(),
                "an unresolved receipt must stay outstanding"
            );
        }

        let authority = ReceiptAuthority {
            error: Cell::new(None),
            receipt: Cell::new(None),
        };
        let result =
            routing::stash_container::route(&authority, admitted, command, None, &mut None).await;
        assert!(matches!(result, Some(routing::Dispatch::Unregistered)));
        Ok(())
    })
}

#[test]
fn stash_container_reads_a_committed_receipt_after_a_lost_acknowledgement()
-> Result<(), Box<dyn Error>> {
    run(async {
        let admitted = positioned()?;
        let payload = WireRequest::Confirm {
            preview: NonZeroU64::MIN,
        }
        .encode();
        let command = oteryn_protocol_oteryn::ClientCommandView {
            command_id: 2,
            command_type: COMMAND_TYPE_STASH_CONTAINER,
            payload: &payload,
        };
        let authority = ReceiptAuthority {
            error: Cell::new(Some(DurabilityError::CommitOutcomeUnknown)),
            receipt: Cell::new(Some(ResultView {
                reply: Reply::Committed(12),
                quote: None,
            })),
        };
        let result =
            routing::stash_container::route(&authority, admitted, command, None, &mut None).await;
        assert!(matches!(
            result,
            Some(routing::Dispatch::CarriedBatch(Reply::Committed(12)))
        ));
        Ok(())
    })
}
