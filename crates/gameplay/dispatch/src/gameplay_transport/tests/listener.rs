/// Admits after `gate` opens; counts calls.
struct GatedAuthority {
    calls: AtomicUsize,
    gate: Notify,
    open: std::sync::atomic::AtomicBool,
}

impl GatedAuthority {
    fn new(open: bool) -> Self {
        Self {
            calls: AtomicUsize::new(0),
            gate: Notify::new(),
            open: std::sync::atomic::AtomicBool::new(open),
        }
    }
    fn release(&self) {
        self.open.store(true, Ordering::SeqCst);
        self.gate.notify_waiters();
    }
}

impl FreshAdmissionAuthority for GatedAuthority {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        while !self.open.load(Ordering::SeqCst) {
            let notified = self.gate.notified();
            if self.open.load(Ordering::SeqCst) {
                break;
            }
            notified.await;
        }
        Ok(AdmittedSession {
            game_session_id: attempt.game_session_id,
            world_id: crate::foundation::WorldId::decode(&CHARACTER)
                .map_err(|_| AdmissionRefusal::Unavailable)?,
            channel_id: crate::foundation::ChannelId::decode(&CHARACTER)
                .map_err(|_| AdmissionRefusal::Unavailable)?,
            runtime_actor: None,
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        })
    }
}

#[derive(Default)]
struct Ends(Mutex<Vec<ConnectionEnd>>);
impl ConnectionObserver for Ends {
    fn ended(&self, end: ConnectionEnd) {
        self.0.lock().expect("ends").push(end);
    }
}
impl Ends {
    fn snapshot(&self) -> Vec<ConnectionEnd> {
        self.0.lock().expect("ends").clone()
    }
}

struct Material {
    server: Arc<rustls::ServerConfig>,
    client: TlsConnector,
    certificate: CertificateDer<'static>,
}

fn material() -> Result<Material, Box<dyn Error>> {
    let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
    let cert: CertificateDer<'static> = generated.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
    let server = tcp_tls::tls_config(vec![cert.clone()], key.into())?;
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert.clone())?;
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
    Ok(Material {
        server,
        client: TlsConnector::from(Arc::new(config)),
        certificate: cert,
    })
}

fn bootstrap_frame() -> Vec<u8> {
    padded_bootstrap_frame(0)
}

/// A bootstrap that carries `padding` bytes in a field the server does not know and skips.
fn padded_bootstrap_frame(padding: usize) -> Vec<u8> {
    fn varint(output: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            output.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
        output.push(value as u8);
    }
    fn field(output: &mut Vec<u8>, key: u64, value: &[u8]) {
        varint(output, key);
        varint(output, value.len() as u64);
        output.extend_from_slice(value);
    }
    let mut payload = vec![0x08, 1, 0x10, 1, 0x18, 1];
    field(&mut payload, 0x2a, b"grant");
    field(&mut payload, 0x32, &CHARACTER);
    field(&mut payload, 0x3a, b"seam-test");
    if padding > 0 {
        field(&mut payload, (100 << 3) | 2, &vec![0; padding]);
    }
    let mut envelope = vec![0x08, 1];
    field(&mut envelope, 0x22, &payload);
    let mut framed = (envelope.len() as u32).to_be_bytes().to_vec();
    framed.extend_from_slice(&envelope);
    framed
}

/// Complete TLS, send a bootstrap, return the first server frame.
async fn admit_client(
    connector: TlsConnector,
    address: SocketAddr,
) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    admit_client_with(connector, address, bootstrap_frame()).await
}

async fn admit_client_with(
    connector: TlsConnector,
    address: SocketAddr,
    bootstrap: Vec<u8>,
) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    let mut stream = connector
        .connect(
            ServerName::try_from("localhost")?,
            TcpStream::connect(address).await?,
        )
        .await?;
    stream.write_all(&bootstrap).await?;
    let mut prefix = [0u8; 4];
    stream.read_exact(&mut prefix).await?;
    let mut body = vec![0; u32::from_be_bytes(prefix) as usize];
    stream.read_exact(&mut body).await?;
    Ok(body)
}

fn runtime() -> Result<tokio::runtime::Runtime, Box<dyn Error>> {
    Ok(tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?)
}

/// Both outputs; the workspace Tokio has no macros.
async fn join<A, B>(a: impl Future<Output = A>, b: impl Future<Output = B>) -> (A, B) {
    let mut a = pin!(a);
    let mut b = pin!(b);
    let (mut left, mut right) = (None, None);
    poll_fn(|context| {
        if left.is_none()
            && let Poll::Ready(value) = a.as_mut().poll(context)
        {
            left = Some(value);
        }
        if right.is_none()
            && let Poll::Ready(value) = b.as_mut().poll(context)
        {
            right = Some(value);
        }
        if left.is_some() && right.is_some() {
            Poll::Ready((left.take().expect("left"), right.take().expect("right")))
        } else {
            Poll::Pending
        }
    })
    .await
}

async fn settle(ms: u64) {
    tokio::time::sleep(Duration::from_millis(ms)).await;
}

#[test]
fn idle_logout_sends_tls_close_notify_through_listener() -> Result<(), Box<dyn Error>> {
    use super::connection::LogoutReply;
    use oteryn_protocol_oteryn::logout::LogoutResult;

    struct IdleLogoutAuthority;

    impl FreshAdmissionAuthority for IdleLogoutAuthority {
        async fn admit(
            &self,
            attempt: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            let mut admitted = GatedAuthority::new(true).admit(attempt).await?;
            admitted.runtime_actor = Some(ExactActorRef::transport_fixture(
                admitted.world_id,
                admitted.channel_id,
            ));
            admitted.first_entry = FirstEntryOutcome::Positioned;
            Ok(admitted)
        }

        async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
            Some(WorldSpatialObservation {
                content_generation: [0x5c; 32],
                actor_position: ActorPosition { x: 0, y: 0, floor: 0 },
            })
        }

        fn gameplay_idle_policy(&self) -> GameplayIdlePolicy {
            GameplayIdlePolicy {
                warning_after_ms: 1,
                removal_after_ms: 2,
            }
        }

        async fn logout(&self, _: AdmittedSession) -> LogoutReply {
            LogoutReply::Result(LogoutResult::Accepted)
        }
    }

    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let result = (|| -> Result<(), Box<dyn Error>> {
                runtime()?.block_on(async {
                    let material = material()?;
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let limits = ListenerLimits::new(1, 1, Duration::from_secs(5)).ok_or("limits")?;
                    let ends = Ends::default();
                    let shutdown = CancellationToken::new();
                    let serve = serve_listener(
                        &listener,
                        &material.server,
                        limits,
                        &IdleLogoutAuthority,
                        &SecureIdentifiers,
                        &ends,
                        &shutdown,
                    );
                    let client = async {
                        let mut stream = material
                            .client
                            .connect(
                                ServerName::try_from("localhost")?,
                                TcpStream::connect(listener.local_addr()?).await?,
                            )
                            .await?;
                        stream.write_all(&bootstrap_frame()).await?;
                        while decode_wire_envelope(&tcp_tls::read_frame(&mut stream).await?)?
                            .message_type()
                            != MessageType::SnapshotCommit
                        {}
                        // The TLS reader reports a bare TCP EOF as UnexpectedEof.
                        Ok::<_, Box<dyn Error>>(stream.read_to_end(&mut Vec::new()).await)
                    };
                    let check = async {
                        let eof = client.await;
                        shutdown.cancel();
                        eof
                    };
                    let ((), eof) =
                        tokio::time::timeout(Duration::from_secs(15), join(serve, check)).await?;
                    let eof = eof?;
                    assert!(matches!(
                        ends.snapshot().as_slice(),
                        [ConnectionEnd::AdmittedThenLoggedOut(_)]
                    ));
                    assert!(eof.is_ok(), "expected TLS close_notify, got {eof:?}");
                    Ok(())
                })
            })();
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "idle logout listener test panicked")?
        .map_err(Into::into)
}

#[test]
fn resource_limits_reject_values_above_registered_maxima() {
    let deadline = Duration::from_secs(1);
    assert!(ListenerLimits::new(MAX_CONNECTIONS, MAX_HANDSHAKE_UNITS, deadline).is_some());
    let full = ListenerLimits::new(MAX_CONNECTIONS, MAX_HANDSHAKE_UNITS, deadline);
    assert!(full.is_some_and(|limits| {
        limits.has_room(MAX_NODE_CONNECTIONS - 1, MAX_CONNECTIONS - 1)
            && !limits.has_room(MAX_NODE_CONNECTIONS - 1, MAX_CONNECTIONS)
            && !limits.has_room(MAX_NODE_CONNECTIONS, 0)
    }));
    assert!(ListenerLimits::new(MAX_CONNECTIONS + 1, MAX_HANDSHAKE_UNITS, deadline).is_none());
    assert!(ListenerLimits::new(MAX_CONNECTIONS, MAX_HANDSHAKE_UNITS + 1, deadline).is_none());
    assert!(ListenerLimits::new(0, 1, deadline).is_none());
    assert!(ListenerLimits::new(1, 0, deadline).is_none());
    assert!(ListenerLimits::new(1, 1, Duration::ZERO).is_none());
}

#[test]
fn resource_connection_budget_backpressures_at_limit() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(2, 2, Duration::from_millis(600)).ok_or("limits")?;
        let authority = GatedAuthority::new(true);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        // Three silent clients: only two fit the budget; the third is not
        // accepted until an entry deadline frees a slot.
        let mut clients = Vec::new();
        for _ in 0..3 {
            clients.push(TcpStream::connect(address).await?);
        }
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            settle(900).await;
            let midway = ends.snapshot().len();
            settle(900).await;
            let finished = ends.snapshot().len();
            shutdown.cancel();
            (midway, finished)
        };
        let ((), (midway, finished)) = join(serve, check).await;
        assert_eq!(midway, 2, "third client must wait for a free slot");
        assert_eq!(finished, 3);
        assert!(
            ends.snapshot()
                .iter()
                .all(|end| *end == ConnectionEnd::TransportFailed)
        );
        assert_eq!(authority.calls.load(Ordering::SeqCst), 0);
        drop(clients);
        Ok(())
    })
}

/// Admits at once and keeps every player online.
struct OnlineAuthority;

impl FreshAdmissionAuthority for OnlineAuthority {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        let mut admitted = GatedAuthority::new(true).admit(attempt).await?;
        admitted.runtime_actor = Some(ExactActorRef::transport_fixture(
            admitted.world_id,
            admitted.channel_id,
        ));
        admitted.first_entry = FirstEntryOutcome::Positioned;
        Ok(admitted)
    }

    async fn observe(&self, _: ExactActorRef) -> Option<WorldSpatialObservation> {
        Some(WorldSpatialObservation {
            content_generation: [0x5c; 32],
            actor_position: ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            },
        })
    }
}

/// The open stream of a player who is in the world.
async fn enter_world(
    connector: &TlsConnector,
    address: SocketAddr,
) -> Result<tokio_rustls::client::TlsStream<TcpStream>, Box<dyn Error>> {
    let mut stream = connector
        .connect(
            ServerName::try_from("localhost")?,
            TcpStream::connect(address).await?,
        )
        .await?;
    stream.write_all(&bootstrap_frame()).await?;
    while decode_wire_envelope(&tcp_tls::read_frame(&mut stream).await?)?.message_type()
        != MessageType::SnapshotCommit
    {}
    Ok(stream)
}

#[test]
fn an_online_player_holds_no_login_place_and_all_connections_stay_bounded()
-> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let result = (|| -> Result<(), Box<dyn Error>> {
                runtime()?.block_on(async {
                    let material = material()?;
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    // One login at a time, two open connections.
                    let limits =
                        ListenerLimits::new(1, 1, Duration::from_secs(5)).ok_or("limits")?;
                    let ends = Ends::default();
                    let shutdown = CancellationToken::new();
                    let serve = serve_listener(
                        &listener,
                        &material.server,
                        limits,
                        &OnlineAuthority,
                        &SecureIdentifiers,
                        &ends,
                        &shutdown,
                    );
                    let check = async {
                        let enter = || {
                            tokio::time::timeout(
                                Duration::from_secs(10),
                                enter_world(&material.client, address),
                            )
                        };
                        let outcome = async {
                            let first = enter().await??;
                            let second = enter().await??;
                            let third = tokio::time::timeout(
                                Duration::from_millis(500),
                                enter_world(&material.client, address),
                            )
                            .await;
                            assert!(third.is_err(), "a third connection must wait");
                            assert!(ends.snapshot().is_empty(), "both players are online");
                            drop(first);
                            let next = enter().await??;
                            drop((second, next));
                            Ok::<_, Box<dyn Error>>(())
                        }
                        .await;
                        shutdown.cancel();
                        outcome
                    };
                    let ((), outcome) =
                        tokio::time::timeout(Duration::from_secs(60), join(serve, check)).await?;
                    outcome
                })
            })();
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "online listener test panicked")?
        .map_err(Into::into)
}

/// Admits only after its own window is spent; the callback step then meets a busy holder.
struct SlowAdmissionAuthority {
    released_after: Option<Duration>,
}

impl FreshAdmissionAuthority for SlowAdmissionAuthority {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        tokio::time::sleep(crate::durability::ROOT_RECOVERY_WINDOW + Duration::from_millis(100))
            .await;
        OnlineAuthority.admit(attempt).await
    }

    async fn prepare_quest_callback_resume(&self, _: &mut AdmittedSession) -> bool {
        let started = tokio::time::Instant::now();
        AdmissionRetryBudget::for_command_with_optional_root(None)
            .retry_unavailable(async || match self.released_after {
                Some(after) if started.elapsed() >= after => Ok(()),
                _ => Err(AdmissionRefusal::Unavailable),
            })
            .await
            .is_ok()
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        OnlineAuthority.observe(actor).await
    }
}

/// The error code that ended the join, or none for a playable session, and the join's length.
async fn join_after_slow_admission(
    released_after: Option<Duration>,
) -> Result<(Option<u32>, Duration), Box<dyn Error>> {
    let material = material()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let limits = ListenerLimits::new(1, 1, Duration::from_secs(5)).ok_or("limits")?;
    let authority = SlowAdmissionAuthority { released_after };
    let ends = Ends::default();
    let shutdown = CancellationToken::new();
    let serve = serve_listener(
        &listener,
        &material.server,
        limits,
        &authority,
        &SecureIdentifiers,
        &ends,
        &shutdown,
    );
    let client = async {
        let mut stream = material
            .client
            .connect(
                ServerName::try_from("localhost")?,
                TcpStream::connect(address).await?,
            )
            .await?;
        let started = tokio::time::Instant::now();
        stream.write_all(&bootstrap_frame()).await?;
        loop {
            let frame = tcp_tls::read_frame(&mut stream).await?;
            let envelope = decode_wire_envelope(&frame)?;
            let refused = match envelope.message_type() {
                MessageType::SnapshotCommit => None,
                MessageType::ProtocolError => Some(
                    oteryn_protocol_oteryn::decode_protocol_error(envelope.payload())?.error_code,
                ),
                _ => continue,
            };
            return Ok::<_, Box<dyn Error>>((refused, started.elapsed()));
        }
    };
    let check = async {
        let outcome = client.await;
        shutdown.cancel();
        outcome
    };
    let ((), outcome) = tokio::time::timeout(Duration::from_secs(60), join(serve, check)).await?;
    outcome
}

#[test]
fn a_slow_admission_leaves_the_held_session_its_own_bounded_window() -> Result<(), Box<dyn Error>> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let result = (|| -> Result<(), Box<dyn Error>> {
                runtime()?.block_on(async {
                    let (released, held) = join(
                        join_after_slow_admission(Some(Duration::from_millis(300))),
                        join_after_slow_admission(None),
                    )
                    .await;
                    let ((released, _), (held, ended_after)) = (released?, held?);
                    assert_eq!(released, None, "a released holder makes the join playable");
                    assert_eq!(
                        held,
                        Some(FoundationProtocolError::SessionJoinUnavailable.code()),
                        "a holder that stays busy still refuses the join"
                    );
                    let window = crate::durability::ROOT_RECOVERY_WINDOW;
                    assert!(
                        ended_after >= window * 2 && ended_after < window * 3,
                        "the held session has exactly one more window: {ended_after:?}"
                    );
                    Ok(())
                })
            })();
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "slow admission listener test panicked")?
        .map_err(Into::into)
}

#[test]
fn released_connection_capacity_wakes_the_isolated_listener() -> Result<(), Box<dyn Error>> {
    struct Completed {
        count: AtomicUsize,
        changed: Notify,
    }
    impl ConnectionObserver for Completed {
        fn ended(&self, end: ConnectionEnd) {
            assert_eq!(end, ConnectionEnd::TransportFailed);
            self.count.fetch_add(1, Ordering::SeqCst);
            self.changed.notify_one();
        }
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let result = (|| -> Result<(), Box<dyn Error>> {
                runtime()?.block_on(tokio::task::LocalSet::new().run_until(async {
                    let material = material()?;
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    let mut clients = Vec::new();
                    for _ in 0..3 {
                        clients.push(TcpStream::connect(address).await?);
                    }
                    // Prime accept readiness outside the serving task, leaving two sockets
                    // queued. Neither a new connection nor the test's timeout wakes serve.
                    drop(listener.accept().await?);
                    let completed = Arc::new(Completed {
                        count: AtomicUsize::new(0),
                        changed: Notify::new(),
                    });
                    let observer = Arc::clone(&completed);
                    let shutdown = CancellationToken::new();
                    let stopping = shutdown.clone();
                    let limits =
                        ListenerLimits::new(1, 1, Duration::from_millis(100)).ok_or("limits")?;
                    let serving = tokio::task::spawn_local(async move {
                        serve_listener(
                            &listener,
                            &material.server,
                            limits,
                            &GatedAuthority::new(true),
                            &SecureIdentifiers,
                            observer.as_ref(),
                            &stopping,
                        )
                        .await;
                    });
                    let result = tokio::time::timeout(Duration::from_secs(3), async {
                        while completed.count.load(Ordering::SeqCst) < 2 {
                            completed.changed.notified().await;
                        }
                    })
                    .await;
                    shutdown.cancel();
                    serving.await?;
                    result?;
                    assert_eq!(completed.count.load(Ordering::SeqCst), 2);
                    drop(clients);
                    Ok(())
                }))
            })();
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "listener capacity fixture thread failed")?
        .map_err(Into::into)
}

/// Admits at once; every ended connection's loss is recorded and its
/// grace expiry then waits until shutdown.
struct LifecycleAuthority {
    inner: GatedAuthority,
    losses: AtomicUsize,
    expiring: AtomicUsize,
}

impl FreshAdmissionAuthority for LifecycleAuthority {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.inner.admit(attempt).await
    }
    async fn lose_control(
        &self,
        _: AdmittedSession,
        _: Duration,
        _: Option<&crate::durability::world_reset::RetiringWorldReset>,
    ) -> ControlLossResult {
        self.losses.fetch_add(1, Ordering::SeqCst);
        ControlLossResult::Recorded
    }
    async fn expire_control_loss(&self, _: AdmittedSession) -> GraceExpiryResult {
        self.expiring.fetch_add(1, Ordering::SeqCst);
        std::future::pending().await
    }
}

/// KILL-REWARD-COMP-1 §1.3 (#1908 Codex P1 4202825538): an abandoned release, whose kill
/// drain may stay deferred or whose kill mark an unknown outcome kept on every attempt, runs
/// past the attempt bound until it ends; a mismatch release stops at it.
#[test]
fn an_abandoned_release_retries_past_the_bound() {
    assert!(retries_release(0, true));
    assert!(retries_release(0, false));
    assert!(!retries_release(EXPIRY_ATTEMPTS, false));
    assert!(retries_release(EXPIRY_ATTEMPTS, true));
    assert!(retries_release(u32::MAX, true));
}

/// Records the loss; the first two grace expiries end unknown.
struct UnknownExpiryAuthority {
    inner: GatedAuthority,
    expiries: AtomicUsize,
}

impl FreshAdmissionAuthority for UnknownExpiryAuthority {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        self.inner.admit(attempt).await
    }
    async fn lose_control(
        &self,
        _: AdmittedSession,
        _: Duration,
        _: Option<&crate::durability::world_reset::RetiringWorldReset>,
    ) -> ControlLossResult {
        ControlLossResult::Recorded
    }
    async fn expire_control_loss(&self, _: AdmittedSession) -> GraceExpiryResult {
        if self.expiries.fetch_add(1, Ordering::SeqCst) < 2 {
            GraceExpiryResult::Unknown
        } else {
            GraceExpiryResult::Released
        }
    }
}

/// The first attempt can spend its whole window without recording loss.
#[test]
fn initial_unknown_control_loss_keeps_its_retry_owner() -> Result<(), Box<dyn Error>> {
    struct FirstReadStalls(AtomicUsize);
    impl FreshAdmissionAuthority for FirstReadStalls {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }
        async fn lose_control(
            &self,
            _: AdmittedSession,
            _: Duration,
            _: Option<&crate::durability::world_reset::RetiringWorldReset>,
        ) -> ControlLossResult {
            if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
                std::future::pending().await
            } else {
                ControlLossResult::Recorded
            }
        }
        async fn expire_control_loss(&self, _: AdmittedSession) -> GraceExpiryResult {
            GraceExpiryResult::Released
        }
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let authority = FirstReadStalls(AtomicUsize::new(0));
            let session = AdmittedSession {
                game_session_id: GameSessionId::decode(&CHARACTER)?,
                world_id: crate::foundation::WorldId::decode(&CHARACTER)?,
                channel_id: crate::foundation::ChannelId::decode(&CHARACTER)?,
                runtime_actor: None,
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            };
            let lost = LostControl {
                pending_join: None,
                reset: None,
                session,
                wait: Duration::ZERO,
            };
            tokio::time::timeout(
                crate::durability::ROOT_RECOVERY_WINDOW * 2,
                control_loss_lifecycle(&authority, lost, &CancellationToken::new()),
            )
            .await?;
            assert_eq!(authority.0.load(Ordering::SeqCst), 2);
            Ok(())
        })
}

/// A connection without a pending join keeps its loss when the settlement of its handoff
/// misses a whole recovery window.
#[test]
fn an_unsettled_handoff_keeps_the_loss_of_its_connection() -> Result<(), Box<dyn Error>> {
    struct LateSettlement {
        ready_at: tokio::time::Instant,
        losses: AtomicUsize,
    }
    impl FreshAdmissionAuthority for LateSettlement {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }
        async fn settle_activity_connection(
            &self,
            admitted: AdmittedSession,
        ) -> Result<AdmittedSession, ()> {
            if tokio::time::Instant::now() < self.ready_at {
                Err(())
            } else {
                Ok(admitted)
            }
        }
        async fn lose_control(
            &self,
            _: AdmittedSession,
            _: Duration,
            _: Option<&crate::durability::world_reset::RetiringWorldReset>,
        ) -> ControlLossResult {
            self.losses.fetch_add(1, Ordering::SeqCst);
            ControlLossResult::Recorded
        }
        async fn expire_control_loss(&self, _: AdmittedSession) -> GraceExpiryResult {
            GraceExpiryResult::Released
        }
    }
    tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build()?
        .block_on(async {
            let authority = LateSettlement {
                ready_at: tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW * 2,
                losses: AtomicUsize::new(0),
            };
            let session = AdmittedSession {
                game_session_id: GameSessionId::decode(&CHARACTER)?,
                world_id: crate::foundation::WorldId::decode(&CHARACTER)?,
                channel_id: crate::foundation::ChannelId::decode(&CHARACTER)?,
                runtime_actor: None,
                first_entry: FirstEntryOutcome::NotApplicable,
                controller: None,
                continuity: SessionContinuity::FRESH,
                item_fence: None,
            };
            let lost = LostControl {
                pending_join: None,
                reset: None,
                session,
                wait: Duration::ZERO,
            };
            tokio::time::timeout(
                crate::durability::ROOT_RECOVERY_WINDOW * 5,
                control_loss_lifecycle(&authority, lost, &CancellationToken::new()),
            )
            .await?;
            assert_eq!(authority.losses.load(Ordering::SeqCst), 1);
            Ok(())
        })
}

/// KILL-REWARD-COMP-1 §1.3: an unknown grace expiry runs again behind the backoff until it
/// reaches a final result.
#[test]
fn an_unknown_grace_expiry_is_retried_until_final() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let authority = UnknownExpiryAuthority {
            inner: GatedAuthority::new(true),
            expiries: AtomicUsize::new(0),
        };
        let session = AdmittedSession {
            game_session_id: GameSessionId::decode(&CHARACTER)?,
            world_id: crate::foundation::WorldId::decode(&CHARACTER)?,
            channel_id: crate::foundation::ChannelId::decode(&CHARACTER)?,
            runtime_actor: None,
            first_entry: FirstEntryOutcome::NotApplicable,
            controller: None,
            continuity: SessionContinuity::FRESH,
            item_fence: None,
        };
        let lost = LostControl {
            pending_join: None,
            reset: None,
            session,
            wait: Duration::ZERO,
        };
        control_loss_lifecycle(&authority, lost, &CancellationToken::new()).await;
        assert_eq!(authority.expiries.load(Ordering::SeqCst), 3);
        Ok(())
    })
}

#[test]
fn resource_loss_lifecycle_holds_no_connection_slot() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(1, 1, Duration::from_millis(600)).ok_or("limits")?;
        let authority = LifecycleAuthority {
            inner: GatedAuthority::new(true),
            losses: AtomicUsize::new(0),
            expiring: AtomicUsize::new(0),
        };
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            // The first admitted client leaves; its grace lifecycle stays pending.
            let first = admit_client(material.client.clone(), address).await;
            settle(200).await;
            let pending = authority.expiring.load(Ordering::SeqCst);
            // With a budget of one connection, a second admission still fits.
            let second = tokio::time::timeout(
                Duration::from_secs(2),
                admit_client(material.client.clone(), address),
            )
            .await;
            // The second client has left too; wait (bounded) until its end is served.
            for _ in 0..40 {
                if authority.losses.load(Ordering::SeqCst) == 2 {
                    break;
                }
                settle(50).await;
            }
            shutdown.cancel();
            (first.is_ok(), pending, matches!(second, Ok(Ok(_))))
        };
        let ((), (first, pending, second)) = join(serve, check).await;
        assert!(first);
        assert_eq!(pending, 1, "first loss must be in its grace lifecycle");
        assert!(
            second,
            "a pending grace lifecycle must not hold the only slot"
        );
        assert_eq!(authority.losses.load(Ordering::SeqCst), 2);
        Ok(())
    })
}

#[test]
fn resource_handshake_units_bound_concurrent_handshakes() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(4, 1, Duration::from_millis(700)).ok_or("limits")?;
        let authority = GatedAuthority::new(true);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        // A peer that never starts TLS holds the only unit until its entry deadline.
        let silent = TcpStream::connect(address).await?;
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            settle(100).await;
            let next = tokio::spawn(admit_client(material.client.clone(), address));
            settle(300).await;
            let calls_while_held = authority.calls.load(Ordering::SeqCst);
            drop(silent);
            let next = next.await;
            shutdown.cancel();
            (calls_while_held, next)
        };
        let ((), (calls_while_held, next)) = join(serve, check).await;
        assert_eq!(calls_while_held, 0);
        let accepted: Vec<u8> = next?.map_err(|error| error.to_string())?;
        assert_eq!(
            decode_wire_envelope(&accepted)?.message_type(),
            MessageType::ServerAccepted
        );
        assert_eq!(authority.calls.load(Ordering::SeqCst), 1);
        Ok(())
    })
}

/// 64 peers that connect and stay silent hold every unit. A login gets one when their handshake
/// deadline ends, long before the entry deadline.
#[test]
fn silent_peers_keep_a_login_out_for_the_handshake_deadline_only() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(MAX_CONNECTIONS, 64, Duration::from_secs(60))
            .and_then(|limits| limits.with_handshake_deadline(Duration::from_secs(1)))
            .ok_or("limits")?;
        let authority = GatedAuthority::new(true);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let mut silent = Vec::new();
        for _ in 0..64 {
            silent.push(TcpStream::connect(address).await?);
        }
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            settle(200).await;
            let login = tokio::spawn(admit_client(material.client.clone(), address));
            settle(300).await;
            let calls_while_held = authority.calls.load(Ordering::SeqCst);
            let login = tokio::time::timeout(Duration::from_secs(20), login).await;
            shutdown.cancel();
            (calls_while_held, login)
        };
        let ((), (calls_while_held, login)) = join(serve, check).await;
        assert_eq!(calls_while_held, 0);
        let accepted: Vec<u8> = login??.map_err(|error| error.to_string())?;
        assert_eq!(
            decode_wire_envelope(&accepted)?.message_type(),
            MessageType::ServerAccepted
        );
        drop(silent);
        Ok(())
    })
}

/// A client that opens its connection ahead of its first frame, as a reconnect does while the
/// old connection still answers, holds no unit meanwhile and is served when it speaks.
#[test]
fn a_connection_opened_ahead_keeps_no_unit_and_may_speak_after_the_handshake_deadline()
-> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(4, 1, Duration::from_secs(30))
            .and_then(|limits| limits.with_handshake_deadline(Duration::from_secs(2)))
            .ok_or("limits")?;
        let authority = GatedAuthority::new(true);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            let connector = material.client.clone();
            let ahead = tokio::spawn(async move {
                let mut stream = connector
                    .connect(
                        ServerName::try_from("localhost")?,
                        TcpStream::connect(address).await?,
                    )
                    .await?;
                settle(3_000).await;
                stream.write_all(&padded_bootstrap_frame(0)).await?;
                let mut prefix = [0u8; 4];
                stream.read_exact(&mut prefix).await?;
                let mut body = vec![0; u32::from_be_bytes(prefix) as usize];
                stream.read_exact(&mut body).await?;
                Ok::<_, Box<dyn Error + Send + Sync>>(body)
            });
            settle(500).await;
            let login = tokio::time::timeout(
                Duration::from_secs(20),
                admit_client(material.client.clone(), address),
            )
            .await;
            let ahead = tokio::time::timeout(Duration::from_secs(20), ahead).await;
            shutdown.cancel();
            (login, ahead)
        };
        let ((), (login, ahead)) = join(serve, check).await;
        for accepted in [
            login?.map_err(|error| error.to_string())?,
            ahead??.map_err(|error| error.to_string())?,
        ] {
            assert_eq!(
                decode_wire_envelope(&accepted)?.message_type(),
                MessageType::ServerAccepted
            );
        }
        Ok(())
    })
}

/// More peers than there are units finish TLS and then stay silent. None of them keeps a login
/// from its unit; only the entry deadline ends them, and until then the number of connections
/// before admission bounds them.
#[test]
fn peers_silent_after_tls_keep_no_login_from_its_handshake_unit() -> Result<(), Box<dyn Error>> {
    const UNITS: usize = 4;
    const SILENT: usize = 3 * UNITS;
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        // No handshake deadline can free a unit within this test.
        let limits = ListenerLimits::new(SILENT + 1, UNITS, Duration::from_secs(60))
            .and_then(|limits| limits.with_handshake_deadline(Duration::from_secs(60)))
            .ok_or("limits")?;
        let authority = GatedAuthority::new(true);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            let result = tokio::time::timeout(Duration::from_secs(30), async {
                let mut silent = Vec::new();
                for _ in 0..SILENT {
                    silent.push(
                        material
                            .client
                            .connect(
                                ServerName::try_from("localhost")?,
                                TcpStream::connect(address).await?,
                            )
                            .await?,
                    );
                }
                let login = admit_client(material.client.clone(), address).await;
                drop(silent);
                login
            })
            .await;
            shutdown.cancel();
            result
        };
        let ((), login) = join(serve, check).await;
        let accepted: Vec<u8> = login?.map_err(|error| error.to_string())?;
        assert_eq!(
            decode_wire_envelope(&accepted)?.message_type(),
            MessageType::ServerAccepted
        );
        Ok(())
    })
}

/// 200 logins are inside the admission at once with 64 handshake units: none of them waits for
/// a unit that another login keeps while it is admitted.
#[test]
fn two_hundred_logins_wait_for_no_handshake_unit() -> Result<(), Box<dyn Error>> {
    const LOGINS: usize = 200;
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let result = (|| -> Result<(), Box<dyn Error>> {
                runtime()?.block_on(async {
                    let material = material()?;
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    let limits = ListenerLimits::new(MAX_CONNECTIONS, 64, Duration::from_secs(20))
                        .ok_or("limits")?;
                    let authority = GatedAuthority::new(false);
                    let ends = Ends::default();
                    let shutdown = CancellationToken::new();
                    let logins: Vec<_> = (0..LOGINS)
                        .map(|_| tokio::spawn(admit_client(material.client.clone(), address)))
                        .collect();
                    let serve = serve_listener(
                        &listener,
                        &material.server,
                        limits,
                        &authority,
                        &SecureIdentifiers,
                        &ends,
                        &shutdown,
                    );
                    let check = async {
                        // The authority answers nobody until every login has reached it.
                        let all_inside = tokio::time::timeout(Duration::from_secs(15), async {
                            while authority.calls.load(Ordering::SeqCst) < LOGINS {
                                settle(10).await;
                            }
                        })
                        .await
                        .is_ok();
                        let inside = authority.calls.load(Ordering::SeqCst);
                        authority.release();
                        let mut accepted = 0;
                        for login in logins {
                            accepted += usize::from(matches!(login.await, Ok(Ok(_))));
                        }
                        shutdown.cancel();
                        (all_inside, inside, accepted)
                    };
                    let ((), (all_inside, inside, accepted)) = join(serve, check).await;
                    assert!(all_inside, "only {inside} logins reached the admission");
                    assert_eq!(accepted, LOGINS);
                    Ok(())
                })
            })();
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "burst listener test panicked")?
        .map_err(Into::into)
}

#[test]
fn a_large_entry_frame_keeps_its_handshake_unit_through_admission() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(4, 1, Duration::from_millis(700)).ok_or("limits")?;
        let authority = GatedAuthority::new(false);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let first = tokio::spawn(admit_client_with(
            material.client.clone(),
            address,
            padded_bootstrap_frame(48 * 1024),
        ));
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            settle(300).await;
            // The first admission retains a large frame, so it holds the only unit; the
            // second client cannot even start TLS and reaches its entry deadline.
            let second = admit_client(material.client.clone(), address).await;
            let calls_while_held = authority.calls.load(Ordering::SeqCst);
            authority.release();
            let first = first.await;
            shutdown.cancel();
            (second.is_err(), calls_while_held, first)
        };
        let ((), (second_failed, calls_while_held, first)) = join(serve, check).await;
        assert!(second_failed);
        assert_eq!(calls_while_held, 1);
        let accepted: Vec<u8> = first?.map_err(|error| error.to_string())?;
        assert_eq!(
            decode_wire_envelope(&accepted)?.message_type(),
            MessageType::ServerAccepted
        );
        assert_eq!(authority.calls.load(Ordering::SeqCst), 1);
        Ok(())
    })
}

#[test]
fn shutdown_completes_admission_in_flight_and_cancels_entry_work() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(4, 4, Duration::from_secs(30)).ok_or("limits")?;
        let authority = GatedAuthority::new(false);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let admitting = tokio::spawn(admit_client(material.client.clone(), address));
        let silent = TcpStream::connect(address).await?;
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            settle(300).await;
            shutdown.cancel();
            settle(300).await;
            // Entry work was cancelled; the admission is still in flight.
            let before_release = ends.snapshot();
            authority.release();
            (before_release, admitting.await)
        };
        let ((), (before_release, admitted)) = join(serve, check).await;
        assert_eq!(before_release, vec![ConnectionEnd::TransportFailed]);
        let accepted: Vec<u8> = admitted?.map_err(|error| error.to_string())?;
        assert_eq!(
            decode_wire_envelope(&accepted)?.message_type(),
            MessageType::ServerAccepted
        );
        let ends = ends.snapshot();
        assert_eq!(ends.len(), 2);
        assert!(matches!(
            ends[1],
            ConnectionEnd::AdmittedThenDisconnected(_)
        ));
        drop(silent);
        Ok(())
    })
}

#[test]
fn transport_negatives_close_without_admission() -> Result<(), Box<dyn Error>> {
    runtime()?.block_on(async {
        let material = material()?;
        let generated = rcgen::generate_simple_self_signed(vec!["localhost".to_owned()])?;
        let _ = generated;
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let limits = ListenerLimits::new(8, 8, Duration::from_secs(5)).ok_or("limits")?;
        let authority = GatedAuthority::new(true);
        let ends = Ends::default();
        let shutdown = CancellationToken::new();
        let serve = serve_listener(
            &listener,
            &material.server,
            limits,
            &authority,
            &SecureIdentifiers,
            &ends,
            &shutdown,
        );
        let check = async {
            let mut outcomes = Vec::new();
            for (tls12, alpn) in [
                (true, Some(b"oteryn-game/1".as_slice())),
                (false, Some(b"wrong".as_slice())),
                (false, None),
            ] {
                let started = std::time::Instant::now();
                let outcome = tokio::time::timeout(
                    Duration::from_secs(10),
                    negative_client(&material, address, tls12, alpn),
                )
                .await;
                outcomes.push((outcome.is_ok(), started.elapsed()));
            }
            shutdown.cancel();
            outcomes
        };
        let ((), outcomes) = join(serve, check).await;
        for (finished, elapsed) in &outcomes {
            assert!(*finished, "client hung after {elapsed:?}");
        }
        assert_eq!(authority.calls.load(Ordering::SeqCst), 0);
        Ok(())
    })
}

async fn negative_client(
    material: &Material,
    address: SocketAddr,
    tls12: bool,
    alpn: Option<&[u8]>,
) -> Result<Vec<u8>, Box<dyn Error + Send + Sync>> {
    let server_cert = material.certificate.clone();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(server_cert)?;
    let version = if tls12 {
        &rustls::version::TLS12
    } else {
        &rustls::version::TLS13
    };
    let mut config = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[version])?
    .with_root_certificates(roots)
    .with_no_client_auth();
    config.alpn_protocols = alpn.map(<[u8]>::to_vec).into_iter().collect();
    let tcp = TcpStream::connect(address).await?;
    let Ok(mut stream) = TlsConnector::from(Arc::new(config))
        .connect(ServerName::try_from("localhost")?, tcp)
        .await
    else {
        return Ok(Vec::new());
    };
    let _ = stream.write_all(&bootstrap_frame()).await;
    let mut output = Vec::new();
    let _ = stream.read_to_end(&mut output).await;
    Ok(output)
}

fn uuid_v7(seed: u8) -> [u8; 16] {
    let mut bytes = [seed; 16];
    bytes[6] = 0x70 | (seed & 0x0f);
    bytes[8] = 0x80 | (seed & 0x3f);
    bytes
}

/// Admissions stay pending together inside the listener's single polling task.
struct HolderTicketAuthority {
    root: DurabilityRoot,
    calls: AtomicUsize,
    changed: Notify,
    release: Notify,
    tickets: Mutex<Vec<bool>>,
    arrived: Mutex<Vec<GameSessionId>>,
    served: Mutex<Vec<GameSessionId>>,
}

impl FreshAdmissionAuthority for HolderTicketAuthority {
    async fn admit(
        &self,
        attempt: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        assert!(crate::gameplay_transport::fixture_checkout(self.root.checkout_ready()).is_err());
        let ticket = self.root.holder_waiter();
        self.tickets.lock().expect("tickets").push(ticket.is_some());
        self.arrived
            .lock()
            .expect("arrived")
            .push(attempt.game_session_id);
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.changed.notify_one();
        self.release.notified().await;
        let pass = self
            .root
            .issue_ready_semantic_pass()
            .await
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        let value: i32 = pass
            .run(|holder, _| {
                Box::pin(async move {
                    Ok(sqlx::query_scalar("SELECT 1")
                        .fetch_one(&mut **holder)
                        .await?)
                })
            })
            .await
            .map_err(|_| AdmissionRefusal::Unavailable)?;
        assert_eq!(value, 1);
        self.served
            .lock()
            .expect("served")
            .push(attempt.game_session_id);
        drop(ticket);
        Err(AdmissionRefusal::Rejected)
    }
}

#[test]
fn listener_shared_task_keeps_independent_holder_tickets_in_fifo_order()
-> Result<(), Box<dyn Error>> {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let result = || -> Result<(), Box<dyn Error>> {
                let runtime = runtime()?;
                tokio::task::LocalSet::new().block_on(&runtime, async {
                    tokio::task::spawn_local(holder_listener_fifo_scenario()).await?
                })
            };
            result().map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "holder listener test panicked")?
        .map_err(Into::into)
}

async fn holder_listener_fifo_scenario() -> Result<(), Box<dyn Error>> {
    use sqlx::Connection;
    let admin_url = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL")?;
    let options: sqlx::postgres::PgConnectOptions = admin_url.parse()?;
    let name = format!(
        "holder_listener_{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
    );
    let mut admin = sqlx::PgConnection::connect_with(&options).await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE DATABASE {name}")))
        .execute(&mut admin)
        .await?;
    let database_options = options.database(&name);
    let database_url = sqlx::ConnectOptions::to_url_lossy(&database_options);
    crate::durability::MigrationExecutor::connect_migration(database_url.as_str())
        .await?
        .apply_embedded_ledger()
        .await?;
    let root = DurabilityRoot::connect_test_runtime(database_url.as_str())?;
    assert!(root.maintain_ready_once().await?);
    let held = crate::gameplay_transport::fixture_checkout(root.checkout_ready())?;
    let authority = HolderTicketAuthority {
        root,
        calls: AtomicUsize::new(0),
        changed: Notify::new(),
        release: Notify::new(),
        tickets: Mutex::new(Vec::new()),
        arrived: Mutex::new(Vec::new()),
        served: Mutex::new(Vec::new()),
    };
    let material = material()?;
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    let shutdown = CancellationToken::new();
    let ends = Ends::default();
    let limits = ListenerLimits::new(2, 2, Duration::from_secs(5)).ok_or("limits")?;
    let serve = serve_listener(
        &listener,
        &material.server,
        limits,
        &authority,
        &SecureIdentifiers,
        &ends,
        &shutdown,
    );
    let clients = join(
        admit_client(material.client.clone(), address),
        admit_client(material.client.clone(), address),
    );
    let check = async {
        let (clients, ()) = join(clients, async {
            while authority.calls.load(Ordering::SeqCst) < 2 {
                authority.changed.notified().await;
            }
            drop(held);
            authority.release.notify_waiters();
        })
        .await;
        shutdown.cancel();
        clients
    };
    let ((), (first, second)) =
        tokio::time::timeout(Duration::from_secs(5), join(serve, check)).await?;
    let tickets = authority.tickets.lock().expect("tickets").clone();
    let served = authority.served.lock().expect("served").clone();
    let arrived = authority.arrived.lock().expect("arrived").clone();
    drop(authority);
    sqlx::query("SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = $1")
        .bind(&name)
        .execute(&mut admin)
        .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("DROP DATABASE {name}")))
        .execute(&mut admin)
        .await?;
    assert!(
        first.is_err() && second.is_err(),
        "the test authority refuses both clients"
    );
    assert_eq!(
        tickets,
        vec![true, true],
        "each connection must hold its own ticket"
    );
    assert_eq!(
        served.len(),
        2,
        "both admissions must execute their durable pass"
    );
    assert_eq!(served, arrived, "holder service must be FIFO");
    Ok(())
}
