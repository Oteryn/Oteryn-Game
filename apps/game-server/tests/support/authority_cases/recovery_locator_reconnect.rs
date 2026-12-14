use super::recovery_locator_postgres::{assert_row, bind_assignment, run};
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};
use crate::durability::content_activation::ContentActivationRequest;
use crate::durability::native_admission_source::{DescriptorRegistration, FreshStoreProvenance};
use crate::foundation::admission_authority_publication::{
    AdmissionAuthorityGuardKeyV1, AdmissionAuthorityPublicationV1,
};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, CharacterId, GameSessionId, MessageType,
};
use crate::native_admission_source::descriptor::ProducerDescriptor;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ed25519_dalek::{Signer, SigningKey};
use oteryn_foundation::CancellationToken;
use oteryn_gameplay_dispatch::gameplay_transport::{
    FreshEvidenceSource, ListenerLimits, SecureIdentifiers,
    composed_test_owner::{
        self, ComposedTestOwner, FreshAdmissionAuthority, ResumeAttempt,
        fresh_fixture::fresh::Source,
    },
    serve_listener,
};
use oteryn_protocol_oteryn::{ClientBootstrapValue, decode_wire_envelope, encode_client_bootstrap};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::Mutex,
};

const AUTHORITY: &str = "platform-test";
const ACCOUNT: &str = "28020304-0506-7008-800a-0b0c0d0e0f28";
const CHARACTER: &str = "29020304-0506-7008-800a-0b0c0d0e0f29";
const WORLD: &str = "2a020304-0506-7008-800a-0b0c0d0e0f2a";
const CHANNEL: &str = "2b020304-0506-7008-800a-0b0c0d0e0f2b";

#[test]
fn recovery_locator_same_session_reconnect_advances_only_on_commit() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run("locator_reconnect", async |h| {
        bind_assignment(h).await?;
        let (evidence, peer) = platform(h, 1).await?;
        let result = exercise(h, &evidence).await;
        peer.abort();
        result
    })
}

/// The fixture Character is interpreted under `content-1`; production pairs the
/// training formula and the authored appearance packet under `s3b-content-1`. Rebind both to
/// the Character's revision, as the dispatch composed fixtures do, so offline training
/// settlement at admission proves the same content context instead of refusing it.
fn content_one_generation(
    world: oteryn_protocol_oteryn::WorldId,
) -> TestResult<(
    oteryn_gameplay_content::content::ContentActivationController,
    oteryn_gameplay_content::content::NativeEntryContentPin,
)> {
    use oteryn_gameplay_content::content::native_gameplay::{NativeGameplayInput, test_support};
    use sha2::Digest;
    const CONTENT: &str = "content-1";
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/spells.manifest.json");
    let mut supplied = NativeGameplayInput::from_manifest(&manifest).map_err(debug)?;
    if supplied.loot_tables.is_none() {
        return Err("the manifest pins loot_tables".into());
    }
    supplied
        .build_training
        .as_mut()
        .ok_or("the manifest pins build training")?
        .content_revision = CONTENT.into();
    let cosmetics = &mut supplied.cosmetics;
    let mut packet: Value = serde_json::from_slice(&cosmetics.bytes)?;
    if packet["availability"] == "authored" {
        packet["authoring"]["document"]["content_revision"] = CONTENT.into();
        cosmetics.bytes = serde_json::to_vec(&packet)?;
        cosmetics.sha256 = sha2::Sha256::digest(&cosmetics.bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
    }
    Ok(test_support::try_activate_input(world, &supplied).map_err(debug)?)
}

async fn exercise(h: &Harness, evidence: &FreshEvidenceSource) -> TestResult {
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs())?;
    let mut readiness = Source::new(now)?;
    readiness
        .rows
        .retain(|row| matches!(row.key, AdmissionAuthorityGuardKeyV1::Runtime(_)));
    h.root
        .publish_runtime_readiness(
            &h.node,
            &AdmissionAuthorityPublicationV1::prepare(&readiness, now).map_err(debug)?,
        )
        .await
        .map_err(debug)?;
    let scope = fixture::scope()?;
    let world = scope.world_id();
    let channel = scope.channel_id().ok_or("Channel")?;
    let (content, pin) = content_one_generation(world)?;
    sqlx::query(
        "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation)
         VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)",
    )
    .bind(world.as_bytes().as_slice())
    .bind(channel.as_bytes().as_slice())
    .execute(&h.pool)
    .await?;
    assert!(
        h.root
            .record_content_activation(&ContentActivationRequest {
                world_id: world,
                channel_id: channel,
                activation_sequence: pin.activation_sequence(),
                previous_sequence: None,
                server_artifact_digest: pin.identity().server_artifact_digest(),
                client_artifact_digest: pin.identity().client_artifact_digest(),
                frame_binding_digest: pin.frame_binding().digest(),
            })
            .await
            .map_err(debug)?,
        "the reconnect fixture must publish its native content activation"
    );
    let room = pin.qualified_room();
    let start = room.entry_start();
    let assignment = h
        .root
        .read_runtime_scope_assignment(scope)
        .await
        .map_err(debug)?
        .ok_or("assignment")?;
    let node = h.node.fact();
    let runtime = Mutex::new(
        ChannelRuntimeV1::from_committed_assignment(
            world,
            channel,
            node.node_id(),
            node.registration_revision(),
            assignment.ownership_generation,
            assignment.source_revision,
            &assignment.decision_identity,
            12,
            ChannelContentPin::from_activation(
                world,
                pin.activation_sequence(),
                pin.identity().server_artifact_digest(),
                pin.identity().client_artifact_digest(),
                pin.frame_binding().digest(),
                room.map_revision_digest(),
                (start.x, start.y, start.floor),
            ),
        )
        .map_err(debug)?,
    );
    let door_content =
        oteryn_gameplay_world::world_runtime::ReferenceContentGeneration::from_content(room.door())
            .map_err(debug)?;
    let generation = fixture::fence(1)?.scope_ownership_generation;
    let fence = oteryn_gameplay_world::world_runtime::ScopeContentGenerationFence::for_test(
        scope,
        generation,
        door_content,
    );
    let door = Mutex::new(
        oteryn_gameplay_world::world_runtime::bind_native_entry_door(
            room.door(),
            &fence,
            scope,
            generation,
        )
        .map_err(debug)?,
    );
    let spells = oteryn_gameplay_spell::spell::cast::v1_spell_book().map_err(debug)?;
    let achievements =
        oteryn_gameplay_social::achievement_catalogue::AchievementCatalogue::embedded()
            .map_err(debug)?;
    let charms =
        oteryn_gameplay_content::content::charm_source::CanonicalCharmCatalogue::embedded()
            .map_err(debug)?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = ComposedTestOwner {
        root: &h.root,
        character: &authority,
        holder: &h.node,
        evidence,
        world_id: world,
        channel_id: channel,
        required_capabilities: composed_test_owner::empty_capabilities(world, channel)?,
        runtime: &runtime,
        room,
        door: &door,
        spells: &spells,
        achievements: &achievements,
        imported_charms: &charms,
    }
    .build();
    owner.active_generation = content.active();

    let (server, trust) = tls(b"oteryn-game/1")?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(trust)?;
    let mut client = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    client.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
    let connector = tokio_rustls::TlsConnector::from(Arc::new(client));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let stop = CancellationToken::new();
    let limits = ListenerLimits::new(4, 2, Duration::from_secs(5)).ok_or("listener limits")?;
    let serving = serve_listener(
        &listener,
        &server,
        limits,
        &owner,
        &SecureIdentifiers,
        &(),
        &stop,
    );
    let scenario = async {
        let mut client = connector
            .connect(
                ServerName::try_from("source.test")?,
                TcpStream::connect(address).await?,
            )
            .await?;
        let fresh = token(false, false)?;
        let frame = encode_client_bootstrap(&ClientBootstrapValue {
            schema_revision: 1,
            character_id: CharacterId::decode(&id(41)).map_err(debug)?,
            admission_material: fresh.as_bytes(),
            client_build_id: "locator-pg",
            supported_capabilities: &[],
        })
        .map_err(debug)?;
        client.write_u32(frame.len().try_into()?).await?;
        client.write_all(&frame).await?;
        let accepted = read_join_frame(&mut client).await?;
        assert_eq!(
            decode_wire_envelope(&accepted)
                .map_err(debug)?
                .message_type(),
            MessageType::ServerAccepted
        );
        assert_row(h, Some((true, 1))).await?;
        // Acceptance acknowledges the durable admission before the playable
        // join snapshot. Disconnect only once that snapshot has committed.
        loop {
            let frame = read_join_frame(&mut client).await?;
            match decode_wire_envelope(&frame).map_err(debug)?.message_type() {
                MessageType::SnapshotBegin | MessageType::SnapshotChunk => {}
                MessageType::SnapshotCommit => break,
                kind => {
                    return Err(
                        format!("unexpected {kind:?} before the join snapshot commit").into(),
                    );
                }
            }
        }
        drop(client);
        let session: Vec<u8> = sqlx::query_scalar(
            "SELECT uuid_send(game_session_id) FROM game_durability_reconnect_sessions",
        )
        .fetch_one(&h.pool)
        .await?;
        let session = GameSessionId::decode(&session).map_err(debug)?;
        // The production listener owns control-loss publication after disconnect.
        loop {
            let lost: bool = sqlx::query_scalar(
                "SELECT session_state=1 FROM game_durability_reconnect_sessions",
            )
            .fetch_one(&h.pool)
            .await?;
            if lost {
                break;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        let transport =
            crate::foundation::AuthenticatedTransportRefV1::decode(&[92; 16]).map_err(debug)?;
        let bad = token(true, true)?;
        let attempt = |recovery_material| ResumeAttempt {
            game_session_id: session,
            recovery_material,
            transport,
            last_applied_server_sequence: 0,
            supported_capabilities: &[],
        };
        assert!(owner.resume(attempt(bad.as_bytes())).await.is_err());
        assert_row(h, Some((true, 1))).await?;
        let credential = token(true, false)?;
        let resumed = owner
            .resume(attempt(credential.as_bytes()))
            .await
            .map_err(debug)?;
        assert_eq!(resumed.continuity.connection_generation, 2);
        assert_row(h, Some((true, 2))).await
    };
    let checked = async {
        let result = tokio::time::timeout(Duration::from_secs(35), Box::pin(scenario)).await;
        stop.cancel();
        result?
    };
    let ((), result) = tokio::join!(Box::pin(serving), checked);
    result
}

async fn read_join_frame(stream: &mut (impl AsyncRead + Unpin)) -> TestResult<Vec<u8>> {
    let length = usize::try_from(stream.read_u32().await?)?;
    if length > 1 << 20 {
        return Err("unbounded join response".into());
    }
    let mut frame = vec![0; length];
    stream.read_exact(&mut frame).await?;
    Ok(frame)
}

pub(super) fn tls(alpn: &[u8]) -> TestResult<(Arc<rustls::ServerConfig>, CertificateDer<'static>)> {
    let material = rcgen::generate_simple_self_signed(vec!["source.test".into()])?;
    let cert = material.cert.der().clone();
    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.clone()],
        PrivatePkcs8KeyDer::from(material.signing_key.serialize_der()).into(),
    )?;
    config.alpn_protocols = vec![alpn.to_vec()];
    Ok((Arc::new(config), cert))
}

pub(super) async fn platform(
    h: &Harness,
    first_revision: u64,
) -> TestResult<(FreshEvidenceSource, tokio::task::JoinHandle<()>)> {
    let (config, cert) = tls(b"http/1.1")?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let descriptor = ProducerDescriptor::new(
        AUTHORITY.into(),
        ("127.0.0.1".into(), listener.local_addr()?.port()),
        "source.test".into(),
        "source.test".into(),
        vec![cert],
        vec![CertificateDer::from(
            include_bytes!("../spell-save-tls-fixture/client.der").to_vec(),
        )],
        PrivateKeyDer::try_from(
            include_bytes!("../spell-save-tls-fixture/client-key.der").to_vec(),
        )?,
    )?;
    let registration = DescriptorRegistration {
        revision: 1,
        facts: vec![1],
        installed_at: 1,
    };
    let provenance = FreshStoreProvenance {
        namespace: "locator-fixture".into(),
        authorization: "owner:test".into(),
        source_authority: AUTHORITY.into(),
        initialized_at: 1,
    };
    h.root
        .record_native_source_descriptor_issuance(
            AUTHORITY,
            registration.clone(),
            Some(provenance.clone()),
        )
        .await?;
    h.root
        .initialize_native_admission_source(&h.node, provenance, registration)
        .await?;
    let peer = tokio::spawn(async move {
        let result: TestResult = async {
        let acceptor = tokio_rustls::TlsAcceptor::from(config);
        for revision in first_revision.. {
            let (tcp, _) = listener.accept().await?;
            let mut stream = acceptor.accept(tcp).await?;
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") && head.len() < 4096 {
                head.push(stream.read_u8().await?);
            }
            let length: usize = std::str::from_utf8(&head)?.lines()
                .find_map(|line| line.strip_prefix("Content-Length: "))
                .ok_or("evidence request length")?.parse()?;
            if length > 1024 { return Err("oversized evidence request".into()); }
            let mut raw = vec![0; length];
            stream.read_exact(&mut raw).await?;
            let request: Value = serde_json::from_slice(&raw)?;
            let operation = request["operation"].as_str().ok_or("evidence operation")?;
            let recovery = operation.contains("Recovery");
            let scope = if recovery { "existing_actor_recovery" } else { "fresh_admission" };
            let mut body = json!({
                "version": if recovery { 2 } else { 1 }, "operation": operation, "result": "observed",
                "source_authority": AUTHORITY, "source_revision": revision.to_string(),
                "decision_identity": revision.to_string(), "clock_uncertainty_seconds": "0",
                "source_observed_at": SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs().to_string(),
            });
            if operation.contains("AccountSecurity") {
                body["account_id"] = request["account_id"].clone();
                body["purpose"] = "platform_security".into();
                body["scope"] = scope.into();
                body["allowed"] = true.into();
                body["minimum_valid_generation"] = "1".into();
            } else {
                body["issuer"] = issuer(recovery).into();
                body["profile"] = profile(recovery).into();
                body["key_purpose"] = scope.into();
                body["key_id"] = request["key_id"].clone();
                body["trusted"] = true.into();
                body["public_key"] = B64.encode(signing_key(recovery).verifying_key().as_bytes()).into();
            }
            let body = body.to_string();
            stream.write_all(format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len(),
            ).as_bytes()).await?;
            stream.shutdown().await?;
        }
        Ok(())
        }.await;
        assert!(result.is_ok(), "fixture peer failed: {result:?}");
    });
    Ok((FreshEvidenceSource::new(descriptor), peer))
}

fn issuer(recovery: bool) -> &'static str {
    if recovery {
        "urn:oteryn:platform:game-recovery"
    } else {
        "urn:oteryn:platform:game-admission"
    }
}

fn profile(recovery: bool) -> &'static str {
    if recovery {
        "oteryn-reauth-recovery-v1"
    } else {
        "oteryn-pre-admission-v1"
    }
}

fn signing_key(recovery: bool) -> SigningKey {
    SigningKey::from_bytes(&[if recovery { 23 } else { 31 }; 32])
}

pub(super) fn token(recovery: bool, wrong_world: bool) -> TestResult<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let header = json!({"alg":"Ed25519","kid":"locator-pg","typ": if recovery { "oteryn-recovery+jwt" } else { "oteryn-admission+jwt" }});
    let mut payload = json!({
        "iss": issuer(recovery), "aud": if recovery { "urn:oteryn:game:recovery" } else { "urn:oteryn:game:admission" },
        "iat":now,"nbf":now,"exp":now+15,"jti": B64.encode([if recovery { 4 } else { 5 }; 32]),
        "profile": profile(recovery), "purpose": if recovery { "existing_actor_recovery" } else { "fresh_entry" },
        "attempt_ref":"00000000-0000-7000-8000-000000000001","account_id":ACCOUNT,"character_id":CHARACTER,
        "world_id": if wrong_world { "00000000-0000-7000-8000-000000000009" } else { WORLD },
        "account_security_generation":"1","protocol_major":1,"transport_profile":1,
        "ruleset_revision":"ruleset-1","content_revision":"content-1","map_revision":"map-1","world_policy_revision":"policy-1",
    });
    if !recovery {
        payload["channel_id"] = CHANNEL.into();
        payload["route_revision"] = "route-1".into();
        payload["runtime_observation_revision"] = "runtime-1".into();
        payload["scope_ownership_generation"] = "1".into();
        payload["offer_revision"] = "offer-1".into();
    }
    let material = format!(
        "{}.{}",
        B64.encode(header.to_string()),
        B64.encode(payload.to_string())
    );
    Ok(format!(
        "{material}.{}",
        B64.encode(signing_key(recovery).sign(material.as_bytes()).to_bytes())
    ))
}
