use super::{TestResult, fixture::debug, house_transfer_fixtures::RecoverySource};
use crate::foundation::{AuthenticatedTransportRefV1, CommandId, CommandRef, GameSessionId};
use crate::gameplay_transport::{
    ComposedFreshAdmission, canonical_uuid,
    connection::{
        AdmissionRefusal, AdmittedSession, ConnectionEnd, ConnectionIdentifiers, ControlLossResult,
        FreshAdmissionAuthority, IDLE_LIVENESS, ResumeAttempt, admit_frame, serve_admitted,
    },
    resume::{PREPARE_TEST_BARRIER, PrepareTestBarrier},
    tcp_tls::{read_frame, write_frame},
};
use oteryn_protocol_oteryn::{
    ClientCommandValue, CommandStatus, MessageType,
    atelier::resources,
    decode_command_result, decode_snapshot_begin, decode_snapshot_chunk, decode_wire_envelope,
    depot_search, encode_client_command, item_view,
    market::{COMMAND_TYPE_MARKET, MarketReply, MarketRequest, encode_reply, encode_request},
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

    pub(super) async fn assert_receipt_code(
        &self,
        pool: &PgPool,
        code: u8,
        offer: [u8; 16],
    ) -> TestResult {
        let outcome: Vec<u8> = sqlx::query_scalar(
            "SELECT outcome FROM game_market_operations
             WHERE occurrence=decode('0101','hex')||$1||$2",
        )
        .bind(self.command.game_session_id().as_bytes().as_slice())
        .bind(self.command.command_id().get().to_be_bytes().as_slice())
        .fetch_one(pool)
        .await?;
        assert_eq!(outcome, [&[code][..], &offer].concat());
        Ok(())
    }

    pub(super) async fn assert_node_local_restart_refused(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        nonce: u8,
    ) -> TestResult {
        assert!(
            !owner
                .states
                .command_ingress
                .pending_reconciliation(self.command)
        );
        let end = self.admit_signed_resume(owner, nonce).await?;
        assert!(
            matches!(end, Err(ConnectionEnd::ResumeUnavailable)),
            "{end:?}"
        );
        self.assert_still_reconnectable(owner).await
    }

    pub(super) async fn assert_foreign_generation_rejected(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        pool: &PgPool,
        nonce: u8,
    ) -> TestResult {
        use sha2::{Digest, Sha256};
        let fence = self.session.item_fence.ok_or("Market issuing fence")?;
        let (world_id, channel_id) = crate::durability::item_transfer::scope_of(&fence)?;
        assert_eq!(self.request.action, 7);
        let mut legacy = Sha256::new();
        legacy.update(b"oteryn:market:v1");
        legacy.update(fence.character_id.as_bytes());
        legacy.update(world_id.as_bytes());
        legacy.update(encode_request(self.request).map_err(debug)?);
        let legacy = legacy.finalize();
        let receipt_binding = |generation: u64| {
            let mut hash = Sha256::new();
            hash.update(b"oteryn:market:receipt:v2");
            hash.update(legacy);
            hash.update(world_id.as_bytes());
            hash.update([1]);
            hash.update(channel_id.as_bytes());
            hash.update(generation.to_le_bytes());
            hash.update(fence.character_lease_generation.to_le_bytes());
            hash.update(fence.scope_ownership_generation.get().to_le_bytes());
            <[u8; 32]>::from(hash.finalize())
        };
        let generation = fence.connection_generation.get();
        let original = receipt_binding(generation);
        let foreign = receipt_binding(generation + 1);
        self.replace_receipt_binding(pool, original, foreign)
            .await?;
        let result = self.attempt(owner, nonce).await;
        self.replace_receipt_binding(pool, foreign, original)
            .await?;
        assert!(matches!(result?, Err(AdmissionRefusal::Rejected)));
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(self.command)
        );
        self.assert_still_reconnectable(owner).await
    }

    /// A client cannot claim the retained reply that recovery synthesizes: the
    /// server never sent sequence `last_applied + 1`, so resume refuses the claim
    /// and leaves the ordinal pending for an honest successor.
    pub(super) async fn assert_unsent_sequence_rejected(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        nonce: u8,
    ) -> TestResult {
        let token = self.recovery_token(nonce, true)?;
        let attempt = ResumeAttempt {
            game_session_id: self.session.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
            last_applied_server_sequence: self.last_applied.checked_add(1).ok_or("sequence")?,
            supported_capabilities: self.session.continuity.selected_capabilities.as_slice(),
        };
        let result = owner.resume(attempt).await;
        assert!(matches!(result, Err(AdmissionRefusal::Rejected)));
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(self.command)
        );
        self.assert_still_reconnectable(owner).await
    }

    async fn replace_receipt_binding(
        &self,
        pool: &PgPool,
        old: [u8; 32],
        new: [u8; 32],
    ) -> TestResult {
        let mut tx = pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let updated = sqlx::query(
            "UPDATE game_market_operations SET request_binding=$3
             WHERE occurrence=decode('0101','hex')||$1||$2 AND request_binding=$4",
        )
        .bind(self.command.game_session_id().as_bytes().as_slice())
        .bind(self.command.command_id().get().to_be_bytes().as_slice())
        .bind(new.as_slice())
        .bind(old.as_slice())
        .execute(&mut *tx)
        .await?;
        assert_eq!(updated.rows_affected(), 1);
        tx.commit().await?;
        Ok(())
    }

    async fn attempt(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        nonce: u8,
    ) -> TestResult<Result<AdmittedSession, AdmissionRefusal>> {
        let token = self.recovery_token(nonce, true)?;
        let proof = std::sync::Arc::new(PrepareTestBarrier::default());
        let attempt = ResumeAttempt {
            game_session_id: self.session.game_session_id,
            recovery_material: token.as_bytes(),
            transport: AuthenticatedTransportRefV1::decode(&[nonce; 16]).map_err(debug)?,
            last_applied_server_sequence: self.last_applied,
            supported_capabilities: self.session.continuity.selected_capabilities.as_slice(),
        };
        let result = PREPARE_TEST_BARRIER
            .scope(proof.clone(), owner.resume(attempt))
            .await;
        assert!(
            tokio::time::timeout(Duration::ZERO, proof.ready.notified())
                .await
                .is_ok(),
            "the signed successor must reach authenticated recovery"
        );
        Ok(result)
    }

    pub(super) async fn assert_refusal_does_not_resume(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        pool: &PgPool,
        nonce: u8,
    ) -> TestResult {
        let before = self.reconnect_state(pool, nonce).await?;
        let result = self.attempt(owner, nonce).await?;
        assert!(
            matches!(result, Err(AdmissionRefusal::Rejected)),
            "a committed Market refusal must not authorize an authenticated successor"
        );
        assert!(
            owner
                .states
                .command_ingress
                .pending_reconciliation(self.command)
        );
        assert_eq!(self.reconnect_state(pool, nonce).await?, before);
        self.assert_still_reconnectable(owner).await?;
        eprintln!("Market cancel refusal rejected signed resume with reconciliation pending");
        Ok(())
    }

    async fn assert_still_reconnectable(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
    ) -> TestResult {
        let current = super::FreshAdmissionStore::from_root(owner.root.clone())
            .current_session(self.session.game_session_id)
            .await?;
        assert_eq!(
            current.session_state(),
            crate::foundation::GameSessionState::Reconnectable
        );
        assert_eq!(
            current.current_connection_generation().get(),
            self.session.continuity.connection_generation
        );
        Ok(())
    }

    pub(super) async fn replay_code(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        code: u8,
        offer: [u8; 16],
        nonce: u8,
    ) -> TestResult {
        let (mut server, mut client) = tokio::io::duplex(1 << 20);
        let transport = Transport {
            session: None,
            nonce,
        };
        let frame = self.resume_frame(nonce, true)?;
        let ordinal = self.command.command_id().get();
        let generation = self.session.continuity.connection_generation + 1;
        let serve = async move {
            let proof = std::sync::Arc::new(PrepareTestBarrier::default());
            let admission = PREPARE_TEST_BARRIER
                .scope(
                    proof.clone(),
                    admit_frame(&mut server, &frame, owner, &transport),
                )
                .await;
            let verified = tokio::time::timeout(Duration::ZERO, proof.ready.notified())
                .await
                .is_ok();
            eprintln!(
                "Market action {} signed successor reached verified recovery={verified}",
                self.request.action
            );
            let admitted = admission.map_err(|end| {
                format!(
                    "signed Market action {} successor admission: {end:?}",
                    self.request.action,
                )
            })?;
            assert_eq!(admitted.game_session_id, self.session.game_session_id);
            assert_eq!(admitted.continuity.connection_generation, generation);
            assert_eq!(admitted.continuity.next_command_id, ordinal + 1);
            assert_eq!(
                admitted.continuity.selected_capabilities,
                self.session.continuity.selected_capabilities
            );
            let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
            assert!(
                matches!(end, ConnectionEnd::AdmittedThenDisconnected(current)
                if current.continuity.next_command_id == ordinal + 1)
            );
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        let drive = async {
            let accepted = read_frame(&mut client).await?;
            assert_eq!(
                decode_wire_envelope(&accepted)
                    .map_err(debug)?
                    .message_type(),
                MessageType::ServerResumeAccepted
            );
            send(&mut client, generation, ordinal, self.request).await?;
            let (status, payload) = read_result(&mut client, ordinal, generation).await?;
            assert_eq!(status, CommandStatus::DuplicateReplay);
            assert_eq!(
                payload,
                encode_reply(&MarketReply {
                    action: self.request.action,
                    code,
                    offer,
                    rows: Vec::new(),
                })
                .map_err(debug)?
            );
            client.shutdown().await?;
            Ok::<_, Box<dyn std::error::Error>>(())
        };
        tokio::time::timeout(Duration::from_secs(30), async {
            tokio::try_join!(serve, drive)
        })
        .await??;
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
        let result = self.admit_signed_resume(owner, nonce).await?;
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

    async fn admit_signed_resume(
        &self,
        owner: &ComposedFreshAdmission<'_, '_, '_>,
        nonce: u8,
    ) -> TestResult<Result<AdmittedSession, ConnectionEnd>> {
        let (mut server, _client) = tokio::io::duplex(1 << 20);
        let transport = Transport {
            session: None,
            nonce,
        };
        Ok(admit_frame(
            &mut server,
            &self.resume_frame(nonce, true)?,
            owner,
            &transport,
        )
        .await)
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
        let token = self.recovery_token(nonce, valid)?;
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

    fn recovery_token(&self, nonce: u8, valid: bool) -> TestResult<String> {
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
        Ok(format!(
            "{message}.{}",
            codec.encode(key.sign(message.as_bytes()).to_bytes())
        ))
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
    let mut snapshot_sequence = None;
    let last_applied = loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotBegin => {
                snapshot_sequence =
                    Some(decode_snapshot_begin(envelope.payload())?.target_server_sequence);
            }
            MessageType::SnapshotCommit => {
                assert_eq!(envelope.connection_generation(), generation);
                // Snapshot envelopes are unsequenced. Commit applies the begin frame's target.
                break snapshot_sequence.ok_or("Market snapshot began without a sequence")?;
            }
            _ => {}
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
