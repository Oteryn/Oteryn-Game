//! Losing the first Game reply must leave the selected character's grant consumed.
use super::{
    ChannelContentPin, Dependencies, TestResult,
    fixture::{self, Harness, debug, id},
    house_transfer_fixtures::RecoverySource,
    preadmission_fixtures::{FrozenAdmissionClock, race_grant},
};
use crate::foundation::{
    AuthenticatedTransportRefV1, CharacterId, FoundationProtocolError, GameSessionId,
};
use crate::gameplay_transport::connection::{
    AdmissionRefusal, ConnectionEnd, ConnectionIdentifiers, LogoutReply, admit_frame,
};
use oteryn_protocol_oteryn::{
    ClientBootstrapValue, encode_client_bootstrap, encode_protocol_error,
};
use std::time::{Duration, SystemTime};
use tokio::io::AsyncReadExt;

#[test]
fn f_uicharacters_lost_admission_reply_cannot_consume_the_same_grant_again() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            fixture::run(async move |admin| {
                let h = Harness::create_with_admission_seed(
                    admin,
                    "uicharacters_lost_reply",
                    true,
                    false,
                )
                .await?;
                let result = lost_reply(&h).await;
                let cleanup = h.cleanup().await;
                result?;
                cleanup
            })
            .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "lost admission reply test panicked")??;
    println!(
        "POSTGRES_CASE_COMPLETED f_uicharacters_lost_admission_reply_cannot_consume_the_same_grant_again"
    );
    Ok(())
}

async fn lost_reply(h: &Harness) -> TestResult {
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_secs();
    let _clock = FrozenAdmissionClock::install(h, i64::try_from(now)?).await?;
    let source = RecoverySource::start_at(h, Some(now)).await?;
    use crate::foundation::admission_authority_publication::{
        AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
    };
    let mut runtime = super::fresh_fixture::fresh::Source::new(i64::try_from(now)?)?;
    runtime
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    let publication =
        AdmissionAuthorityPublicationV1::prepare(&runtime, i64::try_from(now)?).map_err(debug)?;
    h.root
        .publish_runtime_readiness(&h.node, &publication)
        .await
        .map_err(debug)?;
    let mut connection = crate::gameplay_transport::fixture_checkout(h.root.checkout_ready())?;
    sqlx::query("SET ROLE oteryn_game_runtime")
        .execute(&mut *connection)
        .await?;
    let returned = connection
        .return_to_pool_observed_until(std::time::Instant::now() + Duration::from_secs(5))
        .await;
    assert!(matches!(
        returned,
        sqlx::pool::PoolConnectionReturnDisposition::ReturnedToIdle
    ));
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let scope = fixture::fence(1)?.runtime_scope;
    let world = scope.world_id();
    let channel = scope
        .channel_id()
        .ok_or("expected a Channel-scoped fixture")?;
    let deps = Dependencies::with_content_and_capacity(
        ChannelContentPin::test(world),
        crate::content::qualify_native_entry_room(world).map_err(debug)?,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        4,
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.evidence = &source.evidence;
    let grant = race_grant(now)?;
    let character = CharacterId::decode(&id(41)).map_err(debug)?;
    let frame = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: character,
        admission_material: grant.as_bytes(),
        client_build_id: "uicharacters",
        supported_capabilities: &[],
    })
    .map_err(debug)?;

    // The login request has arrived, but the peer disappears before it can receive ServerAccepted.
    let (mut server, client) = tokio::io::duplex(1 << 20);
    drop(client);
    let result = admit_frame(&mut server, &frame, &owner, &Identifiers(91)).await;
    let Err(ConnectionEnd::AdmittedThenDisconnected(admitted)) = result else {
        return Err(format!("committed admission with lost reply expected, got {result:?}").into());
    };
    assert_eq!(admitted.world_id, world);
    assert_eq!(admitted.channel_id, channel);
    let initial = receipt(h).await?;
    assert_eq!(initial.0, character.as_bytes());
    assert_eq!(initial.1, world.as_bytes());
    assert_eq!(initial.2, channel.as_bytes());
    assert_eq!(initial.3, id(91));
    assert_eq!(initial.4, 1);

    // Release the incumbent so ownership checks cannot mask a missing consume receipt.
    assert_eq!(
        owner.logout_session(admitted).await,
        LogoutReply::Result(oteryn_protocol_oteryn::logout::LogoutResult::Accepted)
    );
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let replay = admit_frame(&mut server, &frame, &owner, &Identifiers(92)).await;
    let expected = FoundationProtocolError::AdmissionGrantReplayed;
    assert!(
        matches!(replay, Err(ConnectionEnd::AdmissionRefused(AdmissionRefusal::Classified(code))) if code == expected),
        "{replay:?}"
    );
    drop(server);
    let mut actual = Vec::new();
    client.read_to_end(&mut actual).await?;
    let refusal = encode_protocol_error(expected, 0).map_err(debug)?;
    let mut framed = u32::try_from(refusal.len())?.to_be_bytes().to_vec();
    framed.extend(refusal);
    assert_eq!(actual, framed);
    assert_eq!(receipt(h).await?, initial);
    Ok(())
}

type Receipt = (Vec<u8>, Vec<u8>, Vec<u8>, Vec<u8>, i64);

async fn receipt(h: &Harness) -> TestResult<Receipt> {
    let rows = sqlx::query_as::<_, Receipt>(
        "SELECT uuid_send(character_id), uuid_send(world_id), uuid_send(channel_id),
                uuid_send(game_session_id), connection_generation::bigint
         FROM game_durability_fresh_admission_receipts LIMIT 2",
    )
    .fetch_all(&h.pool)
    .await?;
    let [row]: [Receipt; 1] = rows.try_into().map_err(|rows: Vec<_>| {
        format!("expected exactly one durable receipt, found {}", rows.len())
    })?;
    Ok(row)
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
