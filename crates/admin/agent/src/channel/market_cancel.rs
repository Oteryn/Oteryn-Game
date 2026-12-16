use super::{Agent, Clock, IdempotencyStore, NonceStore, Transport};
use oteryn_admin_contracts::{
    ErrorCode as E, MarketCancelPreviewReceipt, Operation, Request, Response, sign,
};

impl<T: Transport + Clone, S: NonceStore + IdempotencyStore, C: Clock + Clone> Agent<T, S, C> {
    pub(super) fn market_preview_response(
        &self,
        request: &Request,
        receipt: MarketCancelPreviewReceipt,
    ) -> Result<Response, E> {
        if !request.dry_run
            || request.operation != Operation::MarketOfferCancel.name()
            || request.request_id != receipt.request_id
            || request.admin_operation_id != receipt.operation_id
        {
            return Err(E::AdmTargetUnavailable);
        }
        let mut response = self.response(request, Ok(None))?;
        response.game_ledger_id = Some(receipt.ledger_id);
        response.completed_at = Some(receipt.completed_at);
        response.dry_run_preview = Some(receipt.preview);
        response.signature = sign(&response, &self.signing_key).map_err(|_| E::AdmInternal)?;
        Ok(response)
    }
}
