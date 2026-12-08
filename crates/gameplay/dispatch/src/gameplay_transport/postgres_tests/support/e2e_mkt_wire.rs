use super::{TestResult, fixture::debug, house_transfer_fixtures::RecoverySource};
use crate::foundation::{AuthenticatedTransportRefV1, CommandId, CommandRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, canonical_uuid,
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
        FreshAdmissionAuthority, IDLE_LIVENESS, ResumeAttempt, admit_frame, serve_admitted,
    },
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType,
    atelier::resources,
    decode_command_result, decode_snapshot_chunk, decode_wire_envelope, depot_search,
    encode_client_command, item_view,
    market::{COMMAND_TYPE_MARKET, MarketRequest, encode_request},
    recovery::{ClientResumeValue, encode_client_resume},
};
use sqlx::PgPool;
use std::time::Duration;
use tokio::io::AsyncWriteExt;

pub(super) struct Transport {
    pub(super) session: Option<GameSessionId>,
    pub(super) nonce: u8,
}

impl ConnectionIdentifiers for Transport {
    fn game_session_id(&self) -> Option<GameSessionId> {
        self.session
    }

    fn transport_ref(&self) -> Option<AuthenticatedTransportRefV1> {
        AuthenticatedTransportRefV1::decode(&[self.nonce; 16]).ok()
    }
}

pub(super) struct LostMarket {
    session: AdmittedSession,
    last_applied: u64,
    command: CommandRef,
    request: MarketRequest,
}

impl LostMarket {
    pub(super) async fn execute(
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        pool: &PgPool,
        admitted: AdmittedSession,
        request: MarketRequest,
        nonce: u8,
    ) -> TestResult<Self> {
        let ordinal = admitted.continuity.next_command_id;
        let command = CommandRef::new(
            admitted.game_session_id,
            CommandId::new(ordinal).map_err(debug)?,
        );
        let mut lock = pool.begin().await?;
        // Reads and maintenance can finish before the fault is armed. The Market
        // writer needs a row-exclusive lock to insert its command receipt.
        sqlx::query("LOCK TABLE game_market_operations IN SHARE MODE")
            .execute(&mut *lock)
            .await?;
        let blocker: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(&mut *lock)
            .await?;
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let mut serving =
            Box::pin(
                async move { serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await },
            );
        let mut driving = Box::pin(async move {
            let mut last_applied = send(
                &mut client,
                admitted.continuity.connection_generation,
                ordinal,
                request,
            )
            .await?;
            loop {
                match read_frame(&mut client).await {
                    Ok(frame) => {
                        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                        last_applied = last_applied.max(envelope.server_sequence());
                        if envelope.message_type() == MessageType::CommandResult {
                            assert_ne!(
                                decode_command_result(envelope.payload())
                                    .map_err(debug)?
                                    .command_id,
                                ordinal,
                                "first stream received a terminal Market result"
                            );
                        }
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => {
                        return Ok::<_, Box<dyn std::error::Error>>(last_applied);
                    }
                    Err(error) => return Err(error.into()),
                }
            }
        });
        tokio::time::timeout(Duration::from_secs(30), async {
            tokio::select! {
                end = &mut serving => return Err(format!("Market ended before blocked write: {end:?}").into()),
                result = &mut driving => {
                    result?;
                    return Err("first stream closed before blocked Market write".into());
                }
                ready = tokio::time::timeout(Duration::from_secs(5), async {
                    loop {
                        let blocked: bool = sqlx::query_scalar(
                            "SELECT EXISTS(SELECT 1 FROM pg_stat_activity
                             WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid))
                               AND query LIKE 'SELECT game_market_write(%')",
                        ).bind(blocker).fetch_one(pool).await?;
                        if blocked {
                            return Ok::<_, sqlx::Error>(());
                        }
                        tokio::task::yield_now().await;
                    }
                }) => ready??,
            }
            lock.rollback().await?;
            let ((end, committed), observed) = super::fixture::join_two(
                crate::durability::with_stalled_commit_response(serving),
                driving,
            ).await;
            let last_applied = observed?;
            assert!(committed, "the SQL COMMIT completed before its reply was withheld");
            let ConnectionEnd::AdmittedThenDisconnected(session) = end else {
                return Err(format!("lost Market acknowledgement ended with {end:?}").into());
            };
            assert_eq!(session.continuity.next_command_id, ordinal + 1);
            super::maintain_ready(owner.root).await?;
            assert_eq!(owner.lose_control(session, Duration::ZERO, None).await, ControlLossResult::Recorded);
            let current = super::FreshAdmissionStore::from_root(owner.root.clone())
                .current_session(session.game_session_id).await?;
            assert_eq!(current.session_state(), crate::foundation::GameSessionState::Reconnectable);
            assert!(owner.states.lost.lock().map_err(debug)?.contains_key(&session.game_session_id));

            let lost = Self { session, last_applied, command, request };
            let (mut rejected, _peer) = tokio::io::duplex(1 << 20);
            let transport = Transport { session: None, nonce };
            assert!(owner.states.command_ingress.pending_reconciliation(command));
            let before = lost.reconnect_state(pool, nonce).await?;
            let audit = super::e2e_mkt_rows::item_audit(pool).await?;
            let invalid_frame = lost.resume_frame(nonce, false)?;
            let envelope = decode_wire_envelope(&invalid_frame).map_err(debug)?;
            let invalid = envelope.client_resume().map_err(debug)?;
            assert!(matches!(owner.resume(ResumeAttempt {
                game_session_id: invalid.game_session_id,
                recovery_material: invalid.reconnect_material,
                transport: transport.transport_ref().ok_or("test reconnect transport")?,
                last_applied_server_sequence: invalid.last_applied_server_sequence,
                supported_capabilities: invalid.supported_capabilities,
            }).await, Err(AdmissionRefusal::Rejected)), "invalid recovery signature");
            assert_eq!(lost.reconnect_state(pool, nonce).await?, before, "refused resume changed the retained reconnect state");
            assert!(matches!(
                admit_frame(&mut rejected, &invalid_frame, owner, &transport).await,
                Err(ConnectionEnd::ResumeUnavailable)
            ));
            assert_eq!(lost.reconnect_state(pool, nonce).await?, before, "refused resume changed the retained reconnect state");
            assert_eq!(super::e2e_mkt_rows::item_audit(pool).await?, audit);
            assert!(owner.states.command_ingress.pending_reconciliation(command),
                "invalid recovery credentials consumed the pending Market ordinal");
            eprintln!("Market action {} ordinal {ordinal}: COMMIT durable, first result absent, loss published, invalid signature rejected with reconciliation pending, audit and reconnect rows unchanged", request.action);
            Ok(lost)
        }).await?
    }

    pub(super) async fn assert_receipt(&self, pool: &PgPool, offer: [u8; 16]) -> TestResult {
        let outcome: Vec<u8> = sqlx::query_scalar(
            "SELECT outcome FROM game_market_operations
             WHERE occurrence=decode('0101','hex')||$1||$2",
        )
        .bind(self.command.game_session_id().as_bytes().as_slice())
        .bind(self.command.command_id().get().to_be_bytes().as_slice())
        .fetch_one(pool)
        .await?;
        assert_eq!(outcome, [&[1][..], &offer].concat());
        Ok(())
    }

    pub(super) async fn assert_restart_refused(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        pool: &PgPool,
        nonce: u8,
        replacement_generation: u64,
    ) -> TestResult {
        let store = super::FreshAdmissionStore::from_root(owner.root.clone());
        let (session, now) = store
            .current_session_at(self.session.game_session_id)
            .await?;
        assert_eq!(
            session.session_state(),
            crate::foundation::GameSessionState::Reconnectable
        );
        assert!(
            session
                .current_original_grace_deadline()
                .is_some_and(|deadline| now < deadline)
        );

        let session_generation: String = sqlx::query_scalar(
            "SELECT scope_ownership_generation::text FROM game_durability_reconnect_sessions
             WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(self.session.game_session_id.as_bytes().as_slice())
        .fetch_one(pool)
        .await?;
        assert!(session_generation.parse::<u64>()? < replacement_generation);
        assert!(
            store
                .recovery_runtime_publication(self.session.game_session_id)
                .await?
                .is_none(),
            "the replacement scope generation fences the lost session's recovery policy"
        );
        let before = self.reconnect_state(pool, nonce).await?;
        let (mut server, _client) = tokio::io::duplex(1 << 20);
        let transport = Transport {
            session: None,
            nonce,
        };
        let result = admit_frame(
            &mut server,
            &self.resume_frame(nonce, true)?,
            owner,
            &transport,
        )
        .await;
        assert!(
            matches!(result, Err(ConnectionEnd::ResumeUnavailable)),
            "signed Market action {} after restart: {result:?}",
            self.request.action,
        );
        assert_eq!(
            self.reconnect_state(pool, nonce).await?,
            before,
            "refused resume changed the retained reconnect state"
        );
        eprintln!(
            "Market action {} signed resume after scope reassignment: ResumeUnavailable, no transport reservation or attempt increment",
            self.request.action
        );
        Ok(())
    }

    async fn reconnect_state(
        &self,
        pool: &PgPool,
        nonce: u8,
    ) -> TestResult<(i16, Option<Vec<u8>>, String, String)> {
        let (attempts, prepared, grants, retained, reserved): (i16, Option<Vec<u8>>, String, String, bool) = sqlx::query_as(
            "SELECT attempt_count, prepared_attempt_ref,
                coalesce((SELECT jsonb_agg(to_jsonb(g) ORDER BY recovery_grant_nonce)::text
                    FROM game_durability_recovery_grant_consumptions g WHERE g.game_session_id=s.game_session_id), '[]'),
                coalesce((SELECT jsonb_agg(to_jsonb(a) ORDER BY reconnect_attempt_ref)::text
                    FROM game_durability_reconnect_attempts a WHERE a.game_session_id=s.game_session_id), '[]'),
                EXISTS(SELECT 1 FROM game_durability_transport_ref_reservations WHERE transport_ref=$2)
             FROM game_durability_reconnect_sessions s WHERE game_session_id=encode($1,'hex')::uuid",
        )
        .bind(self.session.game_session_id.as_bytes().as_slice())
        .bind(&[nonce; 16][..])
        .fetch_one(pool)
        .await?;
        assert!(!reserved, "refused transport was reserved");
        Ok((attempts, prepared, grants, retained))
    }

    fn resume_frame(&self, nonce: u8, valid: bool) -> TestResult<Vec<u8>> {
        use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as codec};
        use ed25519_dalek::Signer as _;

        let template = RecoverySource::token(nonce)?;
        let (header, rest) = template.split_once('.').ok_or("recovery header")?;
        let (claims, _) = rest.split_once('.').ok_or("recovery claims")?;
        // Use the harness issuer and profile with the subject of this exact stream.
        let mut claims: serde_json::Value = serde_json::from_slice(&codec.decode(claims)?)?;
        let account = self
            .session
            .controller
            .ok_or("original controller")?
            .account_id;
        let fence = self.session.item_fence.ok_or("original item fence")?;
        claims["account_id"] = canonical_uuid(&account).into();
        claims["character_id"] = canonical_uuid(fence.character_id.as_bytes()).into();
        let message = format!("{header}.{}", codec.encode(serde_json::to_vec(&claims)?));
        let key = ed25519_dalek::SigningKey::from_bytes(&[if valid { 23 } else { 24 }; 32]);
        let token = format!(
            "{message}.{}",
            codec.encode(key.sign(message.as_bytes()).to_bytes())
        );
        encode_client_resume(&ClientResumeValue {
            game_session_id: self.session.game_session_id,
            reconnect_material: token.as_bytes(),
            last_applied_server_sequence: self.last_applied,
            schema_revision: 1,
            client_build_id: "e2e-market",
            supported_capabilities: self.session.continuity.selected_capabilities.as_slice(),
        })
        .map_err(debug)
    }
}

/// Inbox and bank gold are read on the fresh stream after its initial snapshot commits.
pub(super) async fn assert_fresh_view(
    client: &mut tokio::io::DuplexStream,
    fresh: AdmittedSession,
    ware: u32,
    inbox_quantity: u32,
    bank_gold: u64,
) -> TestResult {
    let generation = fresh.continuity.connection_generation;
    let mut inventory_seen = false;
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        assert_eq!(envelope.connection_generation(), generation);
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                for domain in decode_snapshot_chunk(envelope.payload()).map_err(debug)?.1 {
                    if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                        let inventory = item_view::decode_character_inventory_with_equip_drop(
                            domain.payload,
                            true,
                        )
                        .map_err(debug)?;
                        assert!(
                            inventory
                                .entries
                                .iter()
                                .chain(inventory.main_backpack.iter())
                                .chain(inventory.equipment.iter().map(|slot| &slot.item))
                                .all(|item| item.item_definition_ref.get() != ware),
                            "the settled ware must be outside carried inventory",
                        );
                        inventory_seen = true;
                    }
                }
            }
            MessageType::SnapshotCommit => break,
            _ => {}
        }
    }
    assert!(inventory_seen, "fresh snapshot omitted carried inventory");

    let client_id = super::e2e_mkt_rows::WARE
        .strip_prefix("oteryn:item.tibia.i")
        .ok_or("Market ware client ID")?
        .parse()?;
    let search = depot_search::encode_request(depot_search::Request::Detail { client_id, tier: 0 })
        .map_err(debug)?;
    let ordinal = fresh.continuity.next_command_id;
    for (command_id, command_type, payload) in [
        (
            ordinal,
            depot_search::COMMAND_TYPE_DEPOT_SEARCH,
            search.as_slice(),
        ),
        (
            ordinal + 1,
            resources::COMMAND_TYPE_ATELIER_RESOURCES_QUERY,
            &[],
        ),
    ] {
        let frame = encode_client_command(
            generation,
            &ClientCommandValue {
                command_id,
                command_type,
                payload,
            },
        )
        .map_err(debug)?;
        write_frame(client, &frame).await?;
    }

    let (status, payload) = read_result(client, ordinal, generation).await?;
    assert_eq!(status, CommandStatus::Accepted, "fresh Depot Search");
    let reply = depot_search::decode_reply(&payload).map_err(debug)?;
    assert_eq!(reply.outcome, depot_search::Outcome::Detailed);
    assert_eq!(
        reply.results,
        [depot_search::SearchResult {
            client_id,
            depot: 0,
            stash: 0,
            inbox: inbox_quantity,
            tiers: vec![depot_search::TierCount {
                tier: 0,
                count: inbox_quantity
            }],
            locations: Vec::new(),
            locations_truncated: false,
        }],
    );

    let (status, payload) = read_result(client, ordinal + 1, generation).await?;
    assert_eq!(status, CommandStatus::Accepted, "fresh bank balance");
    assert_eq!(
        resources::decode_reply(&payload).map_err(debug)?.bank_gold,
        bank_gold
    );
    client.shutdown().await?;
    Ok(())
}

pub(super) async fn send(
    client: &mut tokio::io::DuplexStream,
    generation: u64,
    ordinal: u64,
    request: MarketRequest,
) -> TestResult<u64> {
    let last_applied = loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        if envelope.message_type() == MessageType::SnapshotCommit {
            assert_eq!(envelope.connection_generation(), generation);
            break envelope.server_sequence();
        }
    };
    let payload = encode_request(request).map_err(debug)?;
    let frame = encode_client_command(
        generation,
        &ClientCommandValue {
            command_id: ordinal,
            command_type: COMMAND_TYPE_MARKET,
            payload: &payload,
        },
    )
    .map_err(debug)?;
    write_frame(client, &frame).await?;
    Ok(last_applied)
}

pub(super) async fn read_result(
    client: &mut tokio::io::DuplexStream,
    ordinal: u64,
    generation: u64,
) -> TestResult<(CommandStatus, Vec<u8>)> {
    loop {
        let bytes = read_frame(client).await?;
        let frame = decode_wire_envelope(&bytes).map_err(debug)?;
        if frame.message_type() == MessageType::CommandResult {
            let result = decode_command_result(frame.payload()).map_err(debug)?;
            assert_eq!(frame.connection_generation(), generation);
            assert_eq!(result.command_id, ordinal);
            return Ok((result.status, result.payload.to_vec()));
        }
    }
}
