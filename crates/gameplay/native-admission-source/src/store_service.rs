//! The `SERVICE` profile of Store v1: one character service per unit, decided
//! once by Game and answered with a receipt for a commit and for a refusal.
use super::{
    DeliveryIntent, OperationKind, ProtocolError, RECEIPT_REQUEST_BYTES, decode_intent, wire,
};
use serde_json::{Value, json};

pub const PRODUCT: &str = "oteryn.store.character_service";
const NAME_CHANGE: &str = "store:character-name-change";

/// What an intent asks for. Every other member is common to both forms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceRequest {
    Deliver(ServiceDelivery),
    /// Refund the named delivery unless Game already applied it.
    Refund {
        delivery_operation_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceDelivery {
    pub order_id: String,
    pub purchase_request_id: String,
    pub character_id: String,
    pub world_id: String,
    pub catalog_revision: String,
    pub offer_key: String,
    pub grant_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceIntent {
    operation_id: String,
    entitlement_id: String,
    account_id: String,
    request: ServiceRequest,
    raw: Vec<u8>,
    binding_digest: String,
}

impl ServiceIntent {
    /// Decode the exact bytes that Platform sent or that Game stored.
    pub fn decode(raw: &[u8]) -> Result<Self, ProtocolError> {
        Self::new(decode_intent(raw)?, raw.to_vec())
    }

    pub(super) fn new(intent: DeliveryIntent, raw: Vec<u8>) -> Result<Self, ProtocolError> {
        if intent.unit_kind != "SERVICE" {
            return Err(ProtocolError::Malformed);
        }
        let member = |value: Option<String>| value.ok_or(ProtocolError::Malformed);
        let request = match intent.operation_kind {
            OperationKind::Deliver => ServiceRequest::Deliver(ServiceDelivery {
                order_id: member(intent.order_id)?,
                purchase_request_id: member(intent.purchase_request_id)?,
                character_id: member(intent.character_id)?,
                world_id: member(intent.world_id)?,
                catalog_revision: member(intent.catalog_revision)?,
                offer_key: member(intent.offer_key)?,
                grant_key: member(intent.grant_key)?,
            }),
            OperationKind::RevokeUnclaimed => ServiceRequest::Refund {
                delivery_operation_id: member(intent.delivery_operation_id)?,
            },
            _ => return Err(ProtocolError::Malformed),
        };
        Ok(Self {
            operation_id: intent.operation_id,
            entitlement_id: intent.entitlement_id,
            account_id: intent.account_id,
            request,
            raw,
            binding_digest: intent.binding_digest,
        })
    }

    pub fn operation_id(&self) -> &str {
        &self.operation_id
    }
    pub fn entitlement_id(&self) -> &str {
        &self.entitlement_id
    }
    pub fn account_id(&self) -> &str {
        &self.account_id
    }
    pub const fn request(&self) -> &ServiceRequest {
        &self.request
    }
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }
    pub fn binding_digest(&self) -> &str {
        &self.binding_digest
    }

    const fn kind(&self) -> OperationKind {
        match self.request {
            ServiceRequest::Deliver(_) => OperationKind::Deliver,
            ServiceRequest::Refund { .. } => OperationKind::RevokeUnclaimed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServiceCode {
    Ok,
    NameUnavailable,
    AlreadyOwned,
    LimitReached,
    TargetIneligible,
    LineRevoked,
    LineAlreadyClaimed,
    AccountNotFound,
    GrantUnknown,
    IntentInvalid,
    OperationConflict,
    Unsupported,
}

impl ServiceCode {
    pub const ALL: [Self; 12] = [
        Self::Ok,
        Self::NameUnavailable,
        Self::AlreadyOwned,
        Self::LimitReached,
        Self::TargetIneligible,
        Self::LineRevoked,
        Self::LineAlreadyClaimed,
        Self::AccountNotFound,
        Self::GrantUnknown,
        Self::IntentInvalid,
        Self::OperationConflict,
        Self::Unsupported,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "STORE_OK",
            Self::NameUnavailable => "STORE_SERVICE_NAME_UNAVAILABLE",
            Self::AlreadyOwned => "STORE_SERVICE_ALREADY_OWNED",
            Self::LimitReached => "STORE_SERVICE_LIMIT_REACHED",
            Self::TargetIneligible => "STORE_SERVICE_TARGET_INELIGIBLE",
            Self::LineRevoked => "STORE_LINE_REVOKED",
            Self::LineAlreadyClaimed => "STORE_LINE_ALREADY_CLAIMED",
            Self::AccountNotFound => "STORE_ACCOUNT_NOT_FOUND",
            Self::GrantUnknown => "STORE_GRANT_UNKNOWN",
            Self::IntentInvalid => "STORE_INTENT_INVALID",
            Self::OperationConflict => "STORE_OPERATION_CONFLICT",
            Self::Unsupported => "STORE_UNSUPPORTED",
        }
    }

    pub fn parse(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|known| known.as_str() == code)
    }

    pub const fn outcome(self) -> &'static str {
        if matches!(self, Self::Ok) {
            "COMMITTED"
        } else {
            "REJECTED"
        }
    }
}

/// Encode the receipt of one decision. The caller stores these bytes with the
/// decision and publishes them unchanged on every retry.
pub fn receipt(
    source_authority: &str,
    intent: &ServiceIntent,
    code: ServiceCode,
    generation: &str,
    decided_at: &str,
) -> Result<Vec<u8>, ProtocolError> {
    let valid = match &intent.request {
        ServiceRequest::Deliver(delivery) => match code {
            ServiceCode::NameUnavailable => delivery.offer_key == NAME_CHANGE,
            // Every purchase of a blessing adds a copy.
            ServiceCode::AlreadyOwned => !delivery.offer_key.starts_with("store:blessing:"),
            _ => true,
        },
        ServiceRequest::Refund { .. } => {
            matches!(
                code,
                ServiceCode::Ok | ServiceCode::LineAlreadyClaimed | ServiceCode::OperationConflict
            )
        }
    };
    if !valid {
        return Err(ProtocolError::InvalidInput);
    }
    let mut body = json!({
        "contract_version": 1,
        "operation": wire::operation("receipt"),
        "source_authority": source_authority,
        "issuer_authority": wire::ISSUER,
        "operation_kind": intent.kind(),
        "operation_id": intent.operation_id,
        "binding_digest": intent.binding_digest,
        "outcome": code.outcome(),
        "result_code": code.as_str(),
        "account_id": intent.account_id,
        "entitlement_id": intent.entitlement_id,
        "product_id": PRODUCT,
        "product_version": "1",
        "recovery_generation": generation,
        "decided_at": decided_at,
    });
    if code == ServiceCode::Ok {
        let quantity = match intent.request {
            ServiceRequest::Deliver(_) => "delivered_quantity",
            ServiceRequest::Refund { .. } => "revoked_quantity",
        };
        body[quantity] = Value::from(1);
    }
    let raw = wire::encode("receipt", &body).map_err(|_| ProtocolError::InvalidInput)?;
    if raw.len() > RECEIPT_REQUEST_BYTES {
        return Err(ProtocolError::Oversized);
    }
    Ok(raw.into_bytes())
}
