//! The refused login and the paid rename of a name-locked Character.
use super::fixture::{Harness, debug, id};
use super::{TestResult, maintain_ready};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::store::{
    StoreCharacterService, StoreServiceEffect, StoreServiceOffer, StoreServicePresence,
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, FoundationProtocolError, GameSessionId,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::canonical_uuid;
use crate::gameplay_transport::connection::{
    AdmissionRefusal, AdmittedSession, ConnectionEnd, ConnectionIdentifiers, FirstEntryOutcome,
    admit_frame,
};
use crate::native_admission_source::store::service::{ServiceCode, ServiceIntent};
use tokio::io::AsyncReadExt;

/// One accepted Store purchase of a rename, decided offline as the Store worker does. The
/// writers of the purchase journal are proven by the Store cases. Returns the operation.
pub(super) async fn paid_rename(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    seed: u8,
    name: &str,
    code: ServiceCode,
) -> TestResult<String> {
    const OFFER: &str = "store:character-name-change";
    const QUOTE: &[u8] = b"quote-of-this-buyer";
    let [purchase, operation, entitlement, order] =
        [0, 1, 2, 3].map(|offset| canonical_uuid(&id(seed + offset)));
    let (account, character) = (canonical_uuid(&id(40)), canonical_uuid(&id(41)));
    let world = canonical_uuid(&id(42));
    let catalogue = "1".repeat(64);
    let binding = StoreCharacterService::Rename(name.into())
        .purchase_binding(QUOTE)
        .ok_or("rename binding")?;
    let answer =
        format!(r#"{{"result":"ACCEPTED","order_id":"{order}","operation_ids":["{operation}"]}}"#);
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO store_purchase_requests
             (purchase_request_id,account_id,character_id,binding_digest,state,answer)
         VALUES ($1::uuid,$2::uuid,$3::uuid,sha256($4),2,convert_to($5,'UTF8'))",
    )
    .bind(&purchase)
    .bind(&account)
    .bind(&character)
    .bind(&binding)
    .bind(&answer)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_store_purchase_history
             (purchase_request_id,account_id,character_id,order_id,offer_key,catalog_revision,
              price,currency,purchased_at_ms)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4::uuid,$5,$6,250,'TIBIA_COIN',1)",
    )
    .bind(&purchase)
    .bind(&account)
    .bind(&character)
    .bind(&order)
    .bind(OFFER)
    .bind(&catalogue)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_store_character_service_reservations
             (purchase_request_id,character_id,world_id,requested_name)
         VALUES ($1::uuid,$2::uuid,$3::uuid,$4)",
    )
    .bind(&purchase)
    .bind(&character)
    .bind(&world)
    .bind(name)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    let raw = format!(
        concat!(
            r#"{{"contract_version":1,"operation_kind":"DELIVER","#,
            r#""issuer_authority":"OTERYN_PLATFORM_STORE_AUTHORITY","source_revision":"{seed}","#,
            r#""operation_id":"{operation}","order_id":"{order}","#,
            r#""purchase_request_id":"{purchase}","entitlement_id":"{entitlement}","#,
            r#""account_id":"{account}","character_id":"{character}","world_id":"{world}","#,
            r#""product_id":"oteryn.store.character_service","product_version":"1","#,
            r#""unit_kind":"SERVICE","catalog_revision":"{catalogue}","offer_key":"{offer}","#,
            r#""grant_key":"{offer}","grant_revision":"1","quantity":1,"#,
            r#""issued_at_source":"1792756810","audience":"OTERYN_GAME_STORE"}}"#,
        ),
        seed = seed,
        operation = operation,
        order = order,
        purchase = purchase,
        entitlement = entitlement,
        account = account,
        character = character,
        world = world,
        catalogue = catalogue,
        offer = OFFER,
    );
    let intent = ServiceIntent::decode(raw.as_bytes()).map_err(debug)?;
    maintain_ready(&h.root).await?;
    let decision = h
        .root
        .decide_store_service(
            authority,
            "oteryn-game/store-consumer",
            &intent,
            Some(StoreServiceOffer {
                effect: StoreServiceEffect::CharacterRename,
                quote_binding: QUOTE.to_vec(),
                price: 250,
            }),
            StoreServicePresence::Worker,
        )
        .await
        .map_err(debug)?
        .map_err(debug)?;
    assert_eq!((decision.code, decision.fresh), (code, true));
    Ok(operation)
}

struct Identifiers(u8);

impl ConnectionIdentifiers for Identifiers {
    fn game_session_id(&self) -> Option<GameSessionId> {
        GameSessionId::decode(&id(self.0)).ok()
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
    }
}

pub(super) async fn login(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    token: &str,
    nonce: u8,
) -> TestResult<(Result<AdmittedSession, ConnectionEnd>, Vec<u8>)> {
    maintain_ready(owner.root).await?;
    let frame = oteryn_protocol_oteryn::encode_client_bootstrap(
        &oteryn_protocol_oteryn::ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: token.as_bytes(),
            client_build_id: "namelock-test",
            supported_capabilities: &[],
        },
    )
    .map_err(debug)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let result = admit_frame(&mut server, &frame, owner, &Identifiers(nonce)).await;
    drop(server);
    let mut bytes = Vec::new();
    client.read_to_end(&mut bytes).await?;
    Ok((result, bytes))
}

pub(super) fn require_entry(
    result: Result<AdmittedSession, ConnectionEnd>,
) -> TestResult<AdmittedSession> {
    let admitted = result.map_err(debug)?;
    assert!(matches!(
        admitted.first_entry,
        FirstEntryOutcome::Positioned | FirstEntryOutcome::Reconciled
    ));
    Ok(admitted)
}

pub(super) fn assert_refused(
    (result, bytes): (Result<AdmittedSession, ConnectionEnd>, Vec<u8>),
) -> TestResult {
    let code = FoundationProtocolError::AdmissionCharacterNameLocked;
    assert!(
        matches!(result, Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Classified(actual))) if actual == code)
    );
    let frame = oteryn_protocol_oteryn::encode_protocol_error(code, 0).map_err(debug)?;
    let length = u32::try_from(frame.len())?.to_be_bytes();
    assert_eq!(bytes, [length.as_slice(), frame.as_slice()].concat());
    Ok(())
}
