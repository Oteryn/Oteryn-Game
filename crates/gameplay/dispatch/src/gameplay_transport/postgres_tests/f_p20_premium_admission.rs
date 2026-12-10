//! Wire refusals with a previously issued Premium entitlement.
use super::fixture::{Harness, debug, id};
use super::{Dependencies, TestResult};
use crate::durability::premium_fence::{EntitlementState, PremiumEvidence};
use crate::foundation::{GameSessionId, MessageType};
use crate::gameplay_transport::connection::{AdmissionRefusal, ConnectionEnd};
use crate::gameplay_transport::spell_premium_coordinator::{
    PremiumActivation, RegisteredPremiumClock, SpellPremiumCoordinator, clock_registration,
};
use crate::premium::{PremiumClass, PremiumConsumer, TrustedNow};
use oteryn_protocol_oteryn::decode_wire_envelope;
use oteryn_protocol_oteryn::premium_refusal::PremiumTriggerKind;
use std::sync::Arc;

struct Clock(Option<TrustedNow>);
impl clock_registration::Registered for Clock {}
impl RegisteredPremiumClock for Clock {
    fn read_current_window(&self) -> Option<TrustedNow> {
        self.0
    }
}

fn evidence(now: i64) -> PremiumEvidence {
    PremiumEvidence {
        account_id: id(40),
        producer_revision: "1".repeat(40),
        producer_profile: crate::premium::PRODUCER_PROFILE.to_owned(),
        product_id: crate::premium::PRODUCT_ID.to_owned(),
        product_version: crate::premium::PRODUCT_VERSION,
        entitlement_id: Some("01926c1e-8a40-7c3b-9f2e-5a1d3c4b6e70".to_owned()),
        state: EntitlementState::Active,
        lifecycle_revision: 1,
        authority_revision: 7,
        effective_from_us: now - 60_000_000,
        effective_until_us: now + 3_600_000_000,
        authority_issued_at_us: now,
        authority_valid_until_us: now + 3_600_000_000,
        refresh_after_us: now + 1_800_000_000,
    }
}

enum Refusal {
    Expired,
    Uncertain,
}

#[test]
fn expired_premium_refuses_wire_entry_without_fee_or_placement() -> TestResult {
    run("p20_expired_premium", Refusal::Expired)
}

#[test]
fn uncertain_premium_refuses_wire_entry_without_fee_or_placement() -> TestResult {
    run("p20_uncertain_premium", Refusal::Uncertain)
}

fn run(name: &'static str, case: Refusal) -> TestResult {
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async move |admin| {
        let h = Harness::create_with_admission_seed(admin, name, true, false).await?;
        let result = assert_refusal(&h, case).await;
        let cleanup = h.cleanup().await;
        result.and(cleanup)?;
        println!("POSTGRES_CASE_COMPLETED {name}");
        Ok(())
    })
}

type DurableState = (i64, i64, i64, Option<i32>, Option<i32>, Option<i16>);

async fn durable_state(h: &Harness) -> TestResult<DurableState> {
    Ok(sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_durability_fresh_admission_receipts),
                (SELECT count(*) FROM game_durability_reconnect_sessions),
                (SELECT count(*) FROM game_item_fee_burns),
                p.tile_x, p.tile_y, p.tile_floor
         FROM (VALUES (encode($1,'hex')::uuid)) AS target(character_id)
         LEFT JOIN game_character_last_positions p USING (character_id)",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

async fn assert_refusal(h: &Harness, case: Refusal) -> TestResult {
    use super::house_transfer_fixtures::RecoverySource;
    use crate::foundation::{AuthenticatedTransportRefV1, CharacterId, FoundationProtocolError};
    use crate::gameplay_transport::connection::{ConnectionIdentifiers, admit_frame};
    use oteryn_protocol_oteryn::premium_refusal::{
        CAPABILITY_PREMIUM_REFUSAL_V1, decode_premium_refusal,
    };
    use oteryn_protocol_oteryn::{
        ClientBootstrapValue, decode_protocol_error, encode_client_bootstrap,
    };
    use tokio::io::AsyncReadExt;

    struct Identifiers(u8);

    impl ConnectionIdentifiers for Identifiers {
        fn game_session_id(&self) -> Option<GameSessionId> {
            GameSessionId::decode(&id(self.0)).ok()
        }

        fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
            AuthenticatedTransportRefV1::decode(&[self.0; 16]).ok()
        }
    }

    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?;
    let _admission_clock = super::preadmission_fixtures::FrozenAdmissionClock::install(
        h,
        i64::try_from(now.as_secs())?,
    )
    .await?;
    let source = RecoverySource::start_at(h, Some(now.as_secs())).await?;
    let mut runtime = super::fresh_fixture::fresh::Source::new(i64::try_from(now.as_secs())?)?;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication =
        AdmissionAuthorityPublicationV1::prepare(&runtime, i64::try_from(now.as_secs())?)
            .map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let character = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = super::fixture::fence(1)?.runtime_scope.world_id();
    let deps = Dependencies::with_content_and_capacity(
        super::ChannelContentPin::test(world),
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let mut owner = deps.owner(h, &character);
    owner.evidence = &source.evidence;
    owner.premium_only = true;
    let now_us = i64::try_from(now.as_micros())?;
    let mut proof = evidence(now_us - 10_000_000);
    let window = match case {
        Refusal::Expired => {
            proof.effective_until_us = now_us - 2_000_000;
            TrustedNow::new(now_us, 1_000_000)
        }
        Refusal::Uncertain => None,
    };
    let consumer = Arc::new(PremiumConsumer::default());
    consumer.prove_for_test(proof);
    assert_eq!(
        consumer.class(id(40), TrustedNow::new(now_us - 5_000_000, 1_000_000)),
        PremiumClass::CurrentAuthority,
    );
    assert_eq!(
        consumer.class(id(40), window),
        match case {
            Refusal::Expired => PremiumClass::Expired,
            Refusal::Uncertain => PremiumClass::AuthorityUnavailable,
        },
    );
    let coordinator = SpellPremiumCoordinator::new(
        consumer.clone(),
        Some(Arc::new(Clock(window))),
        Some(PremiumActivation {
            activation_id: "p20-premium-refusal".to_owned(),
            switch_over_us: now_us - 60_000_000,
        }),
        Some(h.root.clone()),
    );
    owner.premium_coordinator = Some(&coordinator);
    owner.premium = crate::premium::refresh::PremiumRefresher::new(consumer, h.root.clone(), None);

    let character_id = CharacterId::decode(&id(41))?;
    let bootstrap = |grant: &str| {
        encode_client_bootstrap(&ClientBootstrapValue {
            schema_revision: 1,
            character_id,
            admission_material: grant.as_bytes(),
            client_build_id: "p20-premium-refusal",
            supported_capabilities: &[CAPABILITY_PREMIUM_REFUSAL_V1],
        })
    };

    let before = durable_state(h).await?;
    let grant = super::preadmission_fixtures::race_grant(now.as_secs())?;
    let frame = bootstrap(&grant)?;
    let (mut server, mut client) = tokio::io::duplex(1 << 16);
    let attempt = Identifiers(90);
    let actors_before = deps.runtime.lock().await.visible_entities().players.len();
    let denied = Box::pin(admit_frame(&mut server, &frame, &owner, &attempt)).await;
    drop(server);
    assert!(matches!(
        denied,
        Err(ConnectionEnd::AdmissionRefused(
            AdmissionRefusal::PremiumRequired(PremiumTriggerKind::PremiumOnlyChannel)
        ))
    ));
    let reply = oteryn_session::read_frame(&mut client)
        .await
        .map_err(|error| format!("missing Premium refusal frame: {error}"))?;
    let envelope = decode_wire_envelope(&reply)?;
    assert_eq!(envelope.message_type(), MessageType::ProtocolError);
    assert_eq!(
        decode_protocol_error(envelope.payload())?.error_code,
        FoundationProtocolError::AdmissionPremiumRequired.code()
    );
    assert_eq!(
        decode_premium_refusal(envelope.payload())?,
        Some(PremiumTriggerKind::PremiumOnlyChannel)
    );
    let mut trailing = Vec::new();
    client.read_to_end(&mut trailing).await?;
    assert!(trailing.is_empty());
    assert_eq!(durable_state(h).await?, before);
    assert_eq!(
        deps.runtime.lock().await.visible_entities().players.len(),
        actors_before
    );
    assert_eq!(
        owner.session_account(attempt.game_session_id().ok_or("attempt session")?),
        None,
    );

    Ok(())
}
