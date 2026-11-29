//! Canonical Game codec for the private Prey Store v2 profile.

use super::{
    DISPLAY_RESPONSE_BYTES, INTENT_RESPONSE_BYTES, LIST_RESPONSE_BYTES, MAX_PAGE, OperationCursor,
    PURCHASE_REQUEST_BYTES, PURCHASE_RESPONSE_BYTES, PendingDelivery, PendingPage, ProtocolError,
    PurchaseStoreOffer, READ_REQUEST_BYTES, RECEIPT_REQUEST_BYTES, RECEIPT_RESPONSE_BYTES,
    ReconcilePage, TransportFailure, digest, ordered, typed, wire,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{ops::Deref, time::Duration};
use wire::{Profile::PreyV2, decode_profile, encode_profile};

/// Game's private Store capability registration, separate from client commands.
pub const CAPABILITY: (u32, &str, u8) = (742, "oteryn.store.prey.v2", 2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    Purchase,
    Pending,
    Read,
    Receipt,
    Reconcile,
}

impl Route {
    pub const fn path(self) -> &'static str {
        match self {
            Self::Purchase => "/internal/v2/products-entitlements/store/purchases",
            Self::Pending => "/internal/v2/products-entitlements/store/operations/pending",
            Self::Read => "/internal/v2/products-entitlements/store/operations/read",
            Self::Receipt => "/internal/v2/products-entitlements/store/operations/receipt",
            Self::Reconcile => "/internal/v2/products-entitlements/store/operations/reconcile",
        }
    }

    const fn request_shape(self) -> &'static str {
        match self {
            Self::Purchase => "purchase-request",
            Self::Pending => "pending-request",
            Self::Read => "read-request",
            Self::Receipt => "receipt",
            Self::Reconcile => "reconcile-request",
        }
    }

    /// Classify transport statuses before parsing the canonical 200 response.
    pub fn response_body(
        self,
        status: u16,
        body: &[u8],
        retry_after: Option<Duration>,
    ) -> Result<&[u8], TransportFailure> {
        if status == 200 && body.len() <= self.response_bytes() {
            return Ok(body);
        }
        if !body.is_empty() {
            return Err(TransportFailure::InvalidResponse);
        }
        Err(match status {
            404 if matches!(self, Self::Read | Self::Receipt) => TransportFailure::NotFound,
            409 if matches!(self, Self::Purchase | Self::Receipt) => TransportFailure::Conflict,
            429 => retry_after
                .map(TransportFailure::RateLimited)
                .unwrap_or(TransportFailure::InvalidResponse),
            503 => TransportFailure::Unavailable,
            _ => TransportFailure::InvalidResponse,
        })
    }

    pub const fn request_bytes(self) -> usize {
        match self {
            Self::Purchase => PURCHASE_REQUEST_BYTES,
            Self::Receipt => RECEIPT_REQUEST_BYTES,
            Self::Pending | Self::Read | Self::Reconcile => READ_REQUEST_BYTES,
        }
    }

    pub const fn response_bytes(self) -> usize {
        match self {
            Self::Purchase => PURCHASE_RESPONSE_BYTES,
            Self::Pending => LIST_RESPONSE_BYTES,
            Self::Read => INTENT_RESPONSE_BYTES,
            Self::Receipt => RECEIPT_RESPONSE_BYTES,
            Self::Reconcile => DISPLAY_RESPONSE_BYTES,
        }
    }
}

pub(super) fn operation(shape: &str) -> Option<&'static str> {
    Some(match shape {
        "purchase-request" => "PurchaseStoreOfferV2",
        "pending-request" => "ListPendingStoreOperationsV2",
        "read-request" => "ReadStoreOperationIntentV2",
        "receipt" | "decision" => "PublishStoreDeliveryReceiptV2",
        "reconcile-request" => "ListStoreOperationStatesV2",
        _ => return None,
    })
}

pub(super) fn unit_kind(key: &str) -> Option<&'static str> {
    match key {
        "store:permanent-prey-slot" => Some("PREY_PERMANENT_SLOT"),
        "store:prey-wildcard" | "store:prey-wildcard-pack-5" => Some("PREY_WILDCARD"),
        _ => None,
    }
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct PaidUnit {
    pub unit_kind: String,
    pub entitlement_id: String,
    pub delivery_operation_id: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(tag = "result", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum PurchaseDecision {
    Accepted {
        order_id: String,
        currency: String,
        total_price: String,
        available_after: String,
        units: [PaidUnit; 1],
    },
    AccountRestricted,
    StaleQuote,
    OfferUnavailable,
    PurchaseDisabled,
    InsufficientBalance,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct PurchaseAnswer {
    pub purchase_request_id: String,
    pub request_digest: String,
    #[serde(flatten)]
    pub decision: PurchaseDecision,
    pub decided_at: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
pub struct IntentFields {
    pub operation_id: String,
    pub source_revision: String,
    pub order_id: String,
    pub entitlement_id: String,
    pub account_id: String,
    pub character_id: String,
    pub world_id: String,
    pub product_id: String,
    pub product_version: String,
    pub unit_kind: String,
    pub catalog_revision: String,
    pub offer_key: String,
    pub grant_key: String,
    pub grant_revision: String,
    pub quantity: u16,
    pub issued_at_source: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct DeliveryIntent {
    fields: IntentFields,
    binding_digest: String,
}

impl DeliveryIntent {
    pub fn binding_digest(&self) -> &str {
        &self.binding_digest
    }
}

impl Deref for DeliveryIntent {
    type Target = IntentFields;

    fn deref(&self) -> &Self::Target {
        &self.fields
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReceiptCode {
    Ok,
    SlotAlreadyOwned,
    WildcardLimit,
    TargetIneligible,
    AccountNotFound,
    GrantUnknown,
    IntentInvalid,
    OperationConflict,
    Unsupported,
}

impl ReceiptCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "STORE_OK",
            Self::SlotAlreadyOwned => "STORE_PREY_SLOT_ALREADY_OWNED",
            Self::WildcardLimit => "STORE_PREY_WILDCARD_LIMIT",
            Self::TargetIneligible => "STORE_PREY_TARGET_INELIGIBLE",
            Self::AccountNotFound => "STORE_ACCOUNT_NOT_FOUND",
            Self::GrantUnknown => "STORE_GRANT_UNKNOWN",
            Self::IntentInvalid => "STORE_INTENT_INVALID",
            Self::OperationConflict => "STORE_OPERATION_CONFLICT",
            Self::Unsupported => "STORE_UNSUPPORTED",
        }
    }

    pub(super) fn is_refusal(code: &str) -> bool {
        [
            Self::SlotAlreadyOwned,
            Self::WildcardLimit,
            Self::TargetIneligible,
            Self::AccountNotFound,
            Self::GrantUnknown,
            Self::IntentInvalid,
            Self::OperationConflict,
            Self::Unsupported,
        ]
        .iter()
        .any(|known| known.as_str() == code)
    }
}

/// Encodes request bytes before transport and checks responses against the
/// caller's immutable request or operation binding.
pub struct PreyStoreCodec<'a> {
    authority: &'a str,
}

impl<'a> PreyStoreCodec<'a> {
    pub const fn new(authority: &'a str) -> Self {
        Self { authority }
    }

    pub fn purchase_request(&self, request: &PurchaseStoreOffer) -> Result<Vec<u8>, ProtocolError> {
        self.request(
            Route::Purchase,
            serde_json::to_value(request).map_err(|_| ProtocolError::InvalidInput)?,
        )
    }

    pub fn purchase_answer(
        &self,
        request_bytes: &[u8],
        raw: &[u8],
    ) -> Result<PurchaseAnswer, ProtocolError> {
        let request = decode_profile(
            PreyV2,
            "purchase-request",
            request_bytes,
            Route::Purchase.request_bytes(),
        )?;
        let answer: PurchaseAnswer = typed(decode_profile(
            PreyV2,
            "purchase-answer",
            raw,
            Route::Purchase.response_bytes(),
        )?)?;
        if request["source_authority"] != self.authority
            || request["purchase_request_id"] != answer.purchase_request_id
            || answer.request_digest != digest(request_bytes)
        {
            return Err(ProtocolError::Malformed);
        }
        if let PurchaseDecision::Accepted {
            currency,
            total_price,
            units: [unit],
            ..
        } = &answer.decision
        {
            let expected_kind = request["offer_key"].as_str().and_then(unit_kind);
            if request["currency"] != currency.as_str()
                || request["unit_price"] != total_price.as_str()
                || expected_kind != Some(unit.unit_kind.as_str())
            {
                return Err(ProtocolError::Malformed);
            }
        }
        Ok(answer)
    }

    pub fn pending_request(&self, cursor: &OperationCursor) -> Result<Vec<u8>, ProtocolError> {
        self.page_request(Route::Pending, cursor)
    }

    pub fn pending_response(
        &self,
        cursor: &OperationCursor,
        raw: &[u8],
    ) -> Result<PendingPage, ProtocolError> {
        let page: PendingPage = typed(decode_profile(
            PreyV2,
            "pending-response",
            raw,
            Route::Pending.response_bytes(),
        )?)?;
        ordered(&page.entries, cursor)?;
        Ok(page)
    }

    pub fn reconcile_request(&self, cursor: &OperationCursor) -> Result<Vec<u8>, ProtocolError> {
        self.page_request(Route::Reconcile, cursor)
    }

    pub fn reconcile_response(
        &self,
        cursor: &OperationCursor,
        raw: &[u8],
    ) -> Result<ReconcilePage, ProtocolError> {
        let page: ReconcilePage = typed(decode_profile(
            PreyV2,
            "reconcile-response",
            raw,
            Route::Reconcile.response_bytes(),
        )?)?;
        let entries: Vec<_> = page
            .operations
            .iter()
            .map(|row| PendingDelivery {
                operation_kind: row.operation_kind,
                operation_id: row.operation_id.clone(),
                source_revision: row.source_revision.clone(),
            })
            .collect();
        ordered(&entries, cursor)?;
        Ok(page)
    }

    pub fn read_request(&self, operation_id: &str) -> Result<Vec<u8>, ProtocolError> {
        self.request(
            Route::Read,
            json!({
                "issuer_authority": wire::ISSUER,
                "operation_kind": "DELIVER",
                "operation_id": operation_id,
            }),
        )
    }

    pub fn decode_intent(
        &self,
        operation_id: &str,
        raw: &[u8],
    ) -> Result<DeliveryIntent, ProtocolError> {
        let fields: IntentFields = typed(decode_profile(
            PreyV2,
            "intent",
            raw,
            Route::Read.response_bytes(),
        )?)?;
        if fields.operation_id != operation_id {
            return Err(ProtocolError::Malformed);
        }
        Ok(DeliveryIntent {
            fields,
            binding_digest: digest(raw),
        })
    }

    pub fn receipt(
        &self,
        intent: &DeliveryIntent,
        code: ReceiptCode,
        generation: &str,
        decided_at: &str,
    ) -> Result<Vec<u8>, ProtocolError> {
        let committed = code == ReceiptCode::Ok;
        let mut value = json!({
            "issuer_authority": wire::ISSUER,
            "operation_kind": "DELIVER",
            "operation_id": intent.operation_id,
            "binding_digest": intent.binding_digest(),
            "outcome": if committed { "COMMITTED" } else { "REJECTED" },
            "result_code": code.as_str(),
            "account_id": intent.account_id,
            "character_id": intent.character_id,
            "world_id": intent.world_id,
            "entitlement_id": intent.entitlement_id,
            "product_id": intent.product_id,
            "product_version": intent.product_version,
            "recovery_generation": generation,
            "decided_at": decided_at,
        });
        if committed {
            value["delivered_quantity"] = intent.quantity.into();
        }
        self.request(Route::Receipt, value)
    }

    fn validated_receipt(
        &self,
        intent: &DeliveryIntent,
        raw: &[u8],
    ) -> Result<Value, ProtocolError> {
        let receipt = decode_profile(PreyV2, "receipt", raw, Route::Receipt.request_bytes())?;
        for (key, expected) in [
            ("source_authority", self.authority),
            ("operation_id", intent.operation_id.as_str()),
            ("binding_digest", intent.binding_digest()),
            ("account_id", intent.account_id.as_str()),
            ("character_id", intent.character_id.as_str()),
            ("world_id", intent.world_id.as_str()),
            ("entitlement_id", intent.entitlement_id.as_str()),
            ("product_id", intent.product_id.as_str()),
            ("product_version", intent.product_version.as_str()),
        ] {
            if receipt[key] != expected {
                return Err(ProtocolError::Malformed);
            }
        }
        if receipt["outcome"] == "COMMITTED" && receipt["delivered_quantity"] != intent.quantity {
            return Err(ProtocolError::Malformed);
        }
        Ok(receipt)
    }

    pub fn validate_receipt(
        &self,
        intent: &DeliveryIntent,
        raw: &[u8],
    ) -> Result<(), ProtocolError> {
        self.validated_receipt(intent, raw).map(|_| ())
    }

    /// Publish saved wire bytes and consider re-attestation only on a peer conflict.
    /// The callback must lock the operation, verify recovery provenance and persist
    /// the replacement in the outbox before returning its bytes.
    pub async fn publish_saved_receipt(
        &self,
        intent: &DeliveryIntent,
        original: &[u8],
        mut send: impl AsyncFnMut(&[u8]) -> Result<(), ProtocolError>,
        persist_reattestation: impl AsyncFnOnce() -> Result<Option<Vec<u8>>, ProtocolError>,
    ) -> Result<(), ProtocolError> {
        let mut expected = self.validated_receipt(intent, original)?;
        let result = send(original).await;
        if result != Err(ProtocolError::Conflict) {
            return result;
        }

        let fresh = persist_reattestation()
            .await?
            .ok_or(ProtocolError::Conflict)?;
        let current = self.validated_receipt(intent, &fresh)?;
        let generation = |receipt: &Value| {
            receipt["recovery_generation"]
                .as_str()
                .and_then(|generation| generation.parse::<u64>().ok())
                .ok_or(ProtocolError::Malformed)
        };
        if generation(&current)? <= generation(&expected)? {
            return Err(ProtocolError::Conflict);
        }
        expected["recovery_generation"] = current["recovery_generation"].clone();
        if expected != current {
            return Err(ProtocolError::Malformed);
        }
        send(&fresh).await
    }

    pub fn receipt_ack(&self, raw: &[u8]) -> Result<(), ProtocolError> {
        decode_profile(
            PreyV2,
            "receipt-answer",
            raw,
            Route::Receipt.response_bytes(),
        )
        .map(|_| ())
    }

    /// Re-encode a validated envelope at a generation authorized by the caller.
    /// The recovery worker must prove provenance and persist the result before sending it.
    pub fn reattest_receipt(
        &self,
        intent: &DeliveryIntent,
        original: &[u8],
        generation: &str,
    ) -> Result<Vec<u8>, ProtocolError> {
        let mut receipt = self.validated_receipt(intent, original)?;
        receipt["recovery_generation"] = generation.into();
        self.request(Route::Receipt, receipt)
    }

    pub fn decision_digest(
        &self,
        intent: &DeliveryIntent,
        raw: &[u8],
    ) -> Result<String, ProtocolError> {
        let mut receipt = self.validated_receipt(intent, raw)?;
        receipt
            .as_object_mut()
            .ok_or(ProtocolError::Malformed)?
            .remove("recovery_generation");
        let decision = encode_profile(PreyV2, "decision", &receipt)?;
        Ok(digest(decision.as_bytes()))
    }

    fn page_request(
        &self,
        route: Route,
        cursor: &OperationCursor,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.request(
            route,
            json!({
                "after_source_revision": cursor.after_source_revision,
                "after_operation_id": cursor.after_operation_id,
                "max_entries": MAX_PAGE,
            }),
        )
    }

    fn request(&self, route: Route, mut fields: Value) -> Result<Vec<u8>, ProtocolError> {
        let shape = route.request_shape();
        fields["contract_version"] = 2.into();
        fields["operation"] = operation(shape).ok_or(ProtocolError::InvalidInput)?.into();
        fields["source_authority"] = self.authority.into();
        let body =
            encode_profile(PreyV2, shape, &fields).map_err(|_| ProtocolError::InvalidInput)?;
        if body.len() > route.request_bytes() {
            return Err(ProtocolError::Oversized);
        }
        Ok(body.into_bytes())
    }
}

/// The dedicated Store peer and its operator-selected scope. The same
/// credential keeps the delivery routes available while sales are disabled.
pub struct Client {
    transport: Box<dyn super::StoreTransport>,
    source_authority: String,
    world: String,
    sales_selected: bool,
}

impl Client {
    pub fn new(
        transport: Box<dyn super::StoreTransport>,
        source_authority: String,
        world: String,
        sales_selected: bool,
    ) -> Self {
        Self {
            transport,
            source_authority,
            world,
            sales_selected,
        }
    }

    pub fn source_authority(&self) -> &str {
        &self.source_authority
    }

    pub fn world(&self) -> &str {
        &self.world
    }

    pub fn sales_selected(&self, world: &str) -> bool {
        self.sales_selected && self.world == world
    }

    pub fn codec(&self) -> PreyStoreCodec<'_> {
        PreyStoreCodec::new(&self.source_authority)
    }

    pub async fn exchange(&mut self, route: Route, bytes: &[u8]) -> Result<Vec<u8>, ProtocolError> {
        self.exchange_with_evidence(route, bytes, None).await
    }

    pub async fn exchange_with_evidence(
        &mut self,
        route: Route,
        bytes: &[u8],
        evidence: Option<&Evidence>,
    ) -> Result<Vec<u8>, ProtocolError> {
        let body = std::str::from_utf8(bytes).map_err(|_| ProtocolError::InvalidInput)?;
        let response = if let Some(evidence) = evidence {
            let encoded =
                serde_json::to_string(evidence).map_err(|_| ProtocolError::InvalidInput)?;
            self.transport
                .exchange_prey_evidence(route, body, &encoded)
                .await
        } else {
            self.transport
                .exchange(super::Operation::StorePreyV2(route), body)
                .await
        };
        response.map_err(|error| match error {
            TransportFailure::NotFound => ProtocolError::NotFound,
            TransportFailure::Conflict => ProtocolError::Conflict,
            TransportFailure::Unavailable => ProtocolError::Transport,
            TransportFailure::InvalidResponse => ProtocolError::Malformed,
            TransportFailure::RateLimited(delay) => ProtocolError::RateLimited(delay),
        })
    }

    pub async fn pending(
        &mut self,
        cursor: &OperationCursor,
    ) -> Result<PendingPage, ProtocolError> {
        let request = self.codec().pending_request(cursor)?;
        let response = self.exchange(Route::Pending, &request).await?;
        self.codec().pending_response(cursor, &response)
    }

    pub async fn reconcile(
        &mut self,
        cursor: &OperationCursor,
    ) -> Result<ReconcilePage, ProtocolError> {
        let request = self.codec().reconcile_request(cursor)?;
        let response = self.exchange(Route::Reconcile, &request).await?;
        self.codec().reconcile_response(cursor, &response)
    }

    pub async fn read_intent(
        &mut self,
        operation: &str,
    ) -> Result<(DeliveryIntent, Vec<u8>), ProtocolError> {
        let request = self.codec().read_request(operation)?;
        let response = self.exchange(Route::Read, &request).await?;
        let intent = self.codec().decode_intent(operation, &response)?;
        if intent.world_id != self.world {
            return Err(ProtocolError::Malformed);
        }
        Ok((intent, response))
    }

    pub async fn publish(
        &mut self,
        receipt: &[u8],
        evidence: Option<&Evidence>,
    ) -> Result<(), ProtocolError> {
        let response = self
            .exchange_with_evidence(Route::Receipt, receipt, evidence)
            .await?;
        self.codec().receipt_ack(&response)
    }
}

/// Optional evidence paired with the canonical body and authenticated by the
/// same purpose-specific TLS identity.
#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Evidence {
    SlotOwnership {
        account_id: String,
        world_id: String,
        recovery_generation: String,
        prey_state_revision: u8,
        owned: bool,
    },
    DeliveryDecision {
        operation_id: String,
        offer_key: String,
        account_id: String,
        character_id: String,
        world_id: String,
        entitlement_id: String,
        quantity: u16,
        recovery_generation: String,
        decision_digest: String,
        no_grant: bool,
    },
}
