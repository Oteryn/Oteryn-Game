use super::*;

pub(super) struct DevClientOutcome {
    pub(super) mechanics: TestResult,
}

pub(super) async fn dev_client<'a>(
    clients: &SeamClients<'a>,
    next_grant: &mut impl FnMut(&str, [u8; 16], u64) -> OwnedGrant<'a>,
) -> TestResult<DevClientOutcome> {
    let &SeamClients {
        address,
        certificate,
        accounts,
        characters,
        world,
        descriptor,
        url,
        ..
    } = clients;
    evidence("stage=dev_client");
    // #162 C1b (owner decision A6-b; coordinator #162 comment 5875470550, option 3 for the door
    // assertion) and C2: the dev/qualification-only native client (`oteryn-dev-client`, a dev-
    // dependency of this crate — `workspace-boundaries.toml` `[dev_edges]`, never walked by the
    // production-closure check) drives one full admission end-to-end over the real loopback
    // TCP+TLS listener, admitted with the same WP5 fixture grant mechanism
    // (`next_grant`/`sign_grant`) every other admission in this file uses. It reads the join
    // snapshot (state domains 1 `WORLD_SPATIAL` and 2 `WORLD_OBJECT_OVERLAY`) and then itself
    // issues the door scenario one command at a time (`step`, `use_object`), decoding every
    // `CommandResult` disposition and server-sequenced delta, using exclusively
    // `oteryn-protocol-oteryn`'s own client-direction codecs — `oteryn-dev-client` holds no codec
    // of its own. `characters[1]` is free here (released to TERMINAL by the `use_wire` stage
    // above), so this is the 4th durable admission. Its connection then closes the same "silent"
    // way `concurrent[0]`/`use_session` above do (the dev client is dropped after its last
    // command, dropping the TLS stream), so it goes through the identical control-loss (60s)
    // then grace-release (100s) cycle before this function returns, keeping the same single
    // committed actor (character[0]'s own final re-admission below) invariant `seam_flow`'s
    // caller checks last.
    //
    // The door's expected join-snapshot entry here is the same construction `use_wire_frames`
    // used for its own final overlay delta above (open then close: revision 0 -> 1 -> 2), which
    // the `use_wire` stage's own byte-for-byte comparison
    // (`frames.get(1..) != Some(expected.as_slice())`) already proved matches what the real
    // server put on the wire — not a fresh-door assumption, and not a live runtime query either,
    // so this holds identically whether this stage is composed locally
    // (`server_seam_real_owners_over_tcp_tls`, `runtime` is `Some`) or run against an
    // externally-running node (`node_boot_seam_against_running_node`, `runtime` is `None` and
    // there is no local door object to query at all). The commands' expected values are derived
    // the way `use_wire_frames` derives its own: the same room, the same cells, the same door
    // key and state keys, CommandIds and server sequences counted from 1 (a fresh GameSession),
    // the spatial revision chain from the join snapshot's baseline, and the door's overlay
    // revision chain from the door revision the join snapshot carried.
    let dev_client_room = crate::content::qualify_native_entry_room(WorldId::decode(&world)?)
        .map_err(|e| format!("dev client native entry room: {e}"))?;
    let dev_client_content_generation = dev_client_room.compiled().client_digest();
    let door_placement = crate::content::accepted::DOOR_CELL.0.as_bytes().to_vec();
    let door_state = crate::content::accepted::DOOR_CLOSED_STATE
        .as_bytes()
        .to_vec();
    let door_revision: u64 = 2;

    let dev_client_generation = platform_generation(descriptor, &accounts[1]).await?;
    let dev_client_grant = next_grant(&accounts[1], characters[1], dev_client_generation);
    let dev_client_token = sign_grant(&dev_client_grant.borrowed(), now_seconds()?);
    let dev_client_character = crate::foundation::CharacterId::decode(&characters[1])?;
    let attempt = join_dev_client(oteryn_dev_client::JoinRequest {
        address,
        server_name: "localhost",
        root_certificate: certificate,
        schema_revision: 1,
        character_id: dev_client_character,
        admission_material: dev_client_token.as_bytes(),
        client_build_id: "oteryn-dev-client/seam-qualification",
        deadline: Duration::from_secs(20),
    })
    .await;
    let mut dev_client = enter_dev_client_phase(async { attempt }, |session| async move {
        release_session(url, session, "dev_client").await
    })
    .await?;
    let dev_client_snapshot = dev_client.join_snapshot().clone();

    let dev_client_session = *dev_client_snapshot.game_session_id.as_bytes();
    let operation: TestResult = async {
    if dev_client_snapshot.world_spatial.content_generation != dev_client_content_generation
        || dev_client_snapshot.world_spatial.actor_position
            != (ActorPosition {
                x: 0,
                y: 0,
                floor: 0,
            })
    {
        return Err(format!(
            "dev client join snapshot world_spatial mismatch: {:?}",
            dev_client_snapshot.world_spatial
        )
        .into());
    }
    if dev_client_snapshot.world_object_overlay.len() != 1 {
        return Err(format!(
            "dev client join snapshot overlay count: {:?}",
            dev_client_snapshot.world_object_overlay
        )
        .into());
    }
    let dev_client_door = &dev_client_snapshot.world_object_overlay[0];
    if dev_client_door.content_generation != dev_client_content_generation
        || dev_client_door.placement != door_placement
        || dev_client_door.state != door_state
        || dev_client_door.revision != door_revision
    {
        return Err(format!(
            "dev client join snapshot native entry door overlay mismatch: {dev_client_door:?} \
             (expected placement={door_placement:?} state={door_state:?} revision={door_revision})"
        )
        .into());
    }
    // A fresh GameSession: baseline spatial revision 1, and the overlay domain revision is the
    // door's own revision (`connection.rs` `serve_admitted`).
    if dev_client_snapshot.world_spatial_revision != 1
        || dev_client_snapshot.world_object_overlay_revision != door_revision
    {
        return Err(format!(
            "dev client join snapshot domain revisions: spatial={} overlay={} (expected 1 and {door_revision})",
            dev_client_snapshot.world_spatial_revision,
            dev_client_snapshot.world_object_overlay_revision,
        )
        .into());
    }
    if committed_admissions(url).await? != 4 {
        return Err("dev client admission did not commit exactly one GameSession".into());
    }
    evidence(&format!(
        "dev_client admission=committed join_snapshot=decoded domain1=world_spatial domain2=world_object_overlay door=native_entry_door door_revision={door_revision} admissions=4",
    ));

    // C2: the dev client itself steps next to the door, USEs it open, steps through the doorway
    // and back out, and USEs it closed: `use_wire_frames`'s east / use-open / north / south /
    // use-close, without its doorway `use` and negative tail. A fresh GameSession numbers
    // CommandIds from 1 and server sequences from 0 exactly as there.
    if dev_client.next_command_id() != 1 || dev_client.last_server_sequence() != 0 {
        return Err(format!(
            "dev client fresh session numbering: next_command_id={} last_server_sequence={}",
            dev_client.next_command_id(),
            dev_client.last_server_sequence()
        )
        .into());
    }
    // Negotiated owners refresh independently after the snapshot. Retain exact
    // values, per-domain revisions and contiguous wire sequences across read batches.
    let mut expected = Vec::new();
    if dev_client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1)
    {
        // This entry room has no city ambience: the initial replacement stops sound.
        expected.push(oteryn_dev_client::SessionEvent::Presentation(
            oteryn_dev_client::AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: vec![oteryn_protocol_oteryn::presentation::PresentationEvent {
                    decision_ordinal: 1,
                    emission_ordinal: 1,
                    kind:
                        oteryn_protocol_oteryn::presentation::PresentationEventKind::AmbientSound {
                            cue_id: 0,
                        },
                }],
            },
        ));
    }
    if dev_client.selected_capabilities().contains(
        &oteryn_protocol_oteryn::chat::private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1,
    ) {
        expected.push(oteryn_dev_client::SessionEvent::ChatChannelList(
            oteryn_dev_client::AppliedDelta {
                server_sequence: expected.len() as u64 + 1,
                base_revision: 1,
                new_revision: 2,
                value: oteryn_protocol_oteryn::chat::private_channel::ChatChannelList::default(),
            },
        ));
    }
    if dev_client
        .selected_capabilities()
        .contains(&oteryn_protocol_oteryn::party_skull::CAPABILITY_PARTY_SKULL_V1)
    {
        let entities = dev_client
            .session_mut()
            .world_entities()
            .ok_or("initial entities")?;
        let players = entities
            .iter()
            .filter(|entity| entity.kind == oteryn_dev_client::EntityKind::Player)
            .collect::<Vec<_>>();
        dev_client_expect("initial visible players", &players.len(), &1)?;
        let own = players[0].entity;
        dev_client_expect(
            "initial icon identity",
            &own.identity,
            entities.own_identity(),
        )?;
        expected.push(oteryn_dev_client::SessionEvent::PartyIcons(
            oteryn_dev_client::AppliedDelta {
                server_sequence: expected.len() as u64 + 1,
                base_revision: dev_client_snapshot.world_spatial_revision,
                new_revision: dev_client_snapshot.world_spatial_revision + 1,
                value: vec![oteryn_protocol_oteryn::party_skull::PartyIcon {
                    entity: own,
                    shield: 0,
                    skull: 0,
                }],
            },
        ));
    }
    let events = tokio::time::timeout(Duration::from_secs(20), async {
        let mut events = Vec::new();
        while events.len() < expected.len() {
            events.extend(dev_client_door_events(&mut dev_client).await?);
        }
        TestResult::Ok(events)
    })
    .await
    .map_err(|_| "initial client pushes timed out")??;
    expect_initial_pushes(&events, &expected)?;
    dev_client_door_scenario(
        &mut dev_client,
        &dev_client_snapshot,
        dev_client_content_generation,
        &door_placement,
        door_revision,
    )
    .await?;
    evidence(&format!(
        "dev_client step_east=moved use_open=committed door_open_revision={} step_through=moved step_out=moved use_close=committed door_closed_revision={} admissions=4",
        door_revision + 1,
        door_revision + 2,
    ));
    // The mechanics are independent of each other: a failing one is recorded and the rest
    // still run, so one node boot reports every failing mechanic, not only the first.
    let mut results = MechanicResults::default();
    let mut blocked_by = None;
    macro_rules! run_mechanic {
        ($mechanic:literal, $operation:expr) => {
            if let Some(prerequisite) = blocked_by {
                keep_going(&mut results, $mechanic, Some(prerequisite), Ok(()));
            } else {
                let failed = keep_going(&mut results, $mechanic, None, $operation);
                if failed && !dev_client.session_mut().is_usable() {
                    blocked_by = Some($mechanic);
                }
            }
        };
    }
    run_mechanic!("guild", client_guild::guild(&mut dev_client).await);
    run_mechanic!("party", client_party::party(&mut dev_client).await);
    run_mechanic!("vip", client_vip::vip(&mut dev_client).await);
    run_mechanic!("player_trade", client_player_trade::player_trade(&mut dev_client).await);
    run_mechanic!("imbue", client_imbue::imbue(&mut dev_client).await);
    run_mechanic!("npc_shop", client_npc_shop::npc_shop(&mut dev_client).await);
    run_mechanic!("stash", client_stash::stash(&mut dev_client).await);
    run_mechanic!("market", client_market::market(&mut dev_client).await);
    run_mechanic!("task_board", client_task_board::task_board(&mut dev_client).await);
    run_mechanic!("prey", client_prey::prey(&mut dev_client).await);
    run_mechanic!("hireling", client_hireling::hireling(&mut dev_client).await);
    run_mechanic!("browse_field", client_browse_field::browse_field(&mut dev_client).await);
    run_mechanic!("daily_boost", client_daily_boost::daily_boost(&mut dev_client).await);
    run_mechanic!("depot_search", client_depot_search::depot_search(&mut dev_client).await);
    run_mechanic!("hotkey_equip", client_hotkey_equip::hotkey_equip(&mut dev_client).await);
    run_mechanic!("item_forge", client_item_forge::item_forge(&mut dev_client).await);
    // The in-process seam has no Platform Store owner.
    if clients.runtime.is_none() {
        run_mechanic!(
            "store_disabled_refusal",
            client_store::store(&mut dev_client, clients.url, false).await
        );
    }
    run_mechanic!("hunt", client_hunt::hunt(&mut dev_client).await);
    run_mechanic!("death", client_death::death(&mut dev_client, clients).await);
    if let Some(prerequisite) = blocked_by {
        keep_going(
            &mut results,
            "disconnect_resume",
            Some(prerequisite),
            Ok(()),
        );
        return mechanics_failed(results);
    }
    let before = dev_client.world_spatial().actor_position;
    let after = before
        .x
        .checked_sub(1)
        .map(|x| ActorPosition { x, ..before });
    match client_disconnect_resume::recover(dev_client, clients, after).await {
        Ok(_dev_client) => {}
        Err(error) => {
            keep_going(&mut results, "disconnect_resume", None, Err(error));
            return mechanics_failed(results);
        }
    };

    mechanics_failed(results)
    }
    .await;

    // Closing the stream starts ordinary control loss. Always wait for terminal release, even
    // when validation or a mechanic returned an error after admission.
    finish_dev_client_after_release(
        operation,
        release_session(url, dev_client_session, "dev_client"),
    )
    .await
}

#[derive(Debug)]
struct JoinAttempt<T> {
    accepted_session: Option<[u8; 16]>,
    outcome: TestResult<T>,
}

async fn join_dev_client(
    request: oteryn_dev_client::JoinRequest<'_>,
) -> JoinAttempt<oteryn_dev_client::DevClientSession> {
    match oteryn_dev_client::connect_session_attempt(request).await {
        Ok(client) => JoinAttempt {
            accepted_session: Some(*client.join_snapshot().game_session_id.as_bytes()),
            outcome: Ok(client),
        },
        Err(error) => {
            let accepted_session = error.accepted_session();
            JoinAttempt {
                accepted_session,
                outcome: Err(format!("dev client join: {}", error.into_source()).into()),
            }
        }
    }
}

async fn enter_dev_client_phase<T>(
    join: impl std::future::Future<Output = JoinAttempt<T>>,
    release: impl AsyncFnOnce([u8; 16]) -> TestResult,
) -> TestResult<T> {
    let attempt = join.await;
    match attempt.outcome {
        Ok(client) => Ok(client),
        Err(primary) => {
            if let Some(session) = attempt.accepted_session {
                let _ = release(session).await;
            }
            Err(primary)
        }
    }
}

pub(super) async fn release_session(url: &str, session: [u8; 16], label: &str) -> TestResult {
    let mut loss_error = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if let Some((1, epoch, grace)) = session_loss_row(url, session).await? {
            let parsed_epoch = epoch.parse::<u64>().ok();
            if (label == "use_wire" && parsed_epoch != Some(1))
                || (label != "use_wire" && parsed_epoch.filter(|epoch| *epoch > 0).is_none())
                || !(58..=62).contains(&grace)
            {
                loss_error = Some(format!("{label} loss epoch={epoch} grace={grace}"));
            }
            break;
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{label} session never became reconnectable").into());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    let deadline = tokio::time::Instant::now() + Duration::from_secs(100);
    while !matches!(session_loss_row(url, session).await?, Some((3, _, _))) {
        if tokio::time::Instant::now() >= deadline {
            return Err(format!("{label} session was not released after grace").into());
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    evidence(&format!("{label} released=terminal"));
    if let Some(error) = loss_error {
        Err(error.into())
    } else {
        Ok(())
    }
}

pub(super) async fn finish_after_release(
    operation: TestResult,
    release: impl std::future::Future<Output = TestResult>,
) -> TestResult {
    let cleanup = release.await;
    match operation {
        Err(primary) => Err(primary),
        Ok(()) => cleanup,
    }
}

async fn finish_dev_client_after_release(
    operation: TestResult,
    release: impl std::future::Future<Output = TestResult>,
) -> TestResult<DevClientOutcome> {
    let cleanup = release.await;
    match (operation, cleanup) {
        (Err(primary), Err(_)) => Err(primary),
        (mechanics, Ok(())) => Ok(DevClientOutcome { mechanics }),
        (Ok(()), Err(cleanup)) => Err(cleanup),
    }
}

#[derive(Default)]
pub(super) struct MechanicResults {
    failed: Vec<String>,
    blocked: Vec<String>,
}

/// Records one mechanic of a stage that goes on after it.
pub(super) fn keep_going(
    results: &mut MechanicResults,
    mechanic: &'static str,
    blocked_by: Option<&'static str>,
    result: TestResult,
) -> bool {
    if let Some(prerequisite) = blocked_by {
        evidence(&format!(
            "mechanic={mechanic} result=BLOCKED by={prerequisite}"
        ));
        results
            .blocked
            .push(format!("{mechanic} by {prerequisite}"));
        false
    } else if let Err(error) = result {
        evidence(&format!("mechanic={mechanic} result=FAIL"));
        results.failed.push(format!("{mechanic}: {error}"));
        true
    } else {
        false
    }
}

/// The stage fails once, naming every mechanic that failed in it.
pub(super) fn mechanics_failed(results: MechanicResults) -> TestResult {
    if results.failed.is_empty() && results.blocked.is_empty() {
        Ok(())
    } else {
        let blocked = if results.blocked.is_empty() {
            String::new()
        } else {
            format!(
                "; {} blocked: {}",
                results.blocked.len(),
                results.blocked.join("; ")
            )
        };
        if results.failed.is_empty() {
            Err(format!(
                "{} blocked: {}",
                results.blocked.len(),
                results.blocked.join("; ")
            )
            .into())
        } else {
            Err(format!(
                "{} failed: {}{blocked}",
                results.failed.len(),
                results.failed.join("; ")
            )
            .into())
        }
    }
}

#[cfg(test)]
#[test]
fn keep_going_classifies_dependent_failure_as_blocked() {
    let mut results = MechanicResults::default();
    assert!(!keep_going(
        &mut results,
        "dependent",
        Some("prerequisite"),
        Err("must not be reported as its own failure".into()),
    ));
    assert!(results.failed.is_empty());
    assert_eq!(results.blocked, ["dependent by prerequisite"]);
}

#[cfg(test)]
#[test]
fn early_return_after_admission_still_releases_lease() -> TestResult {
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let released = Cell::new(false);
        let result = finish_after_release(Err("validation failed".into()), async {
            released.set(true);
            Ok(())
        })
        .await;
        assert!(result.is_err());
        assert!(released.get());
        Ok(())
    })
}

#[cfg(test)]
#[test]
fn primary_failure_survives_cleanup_failure() -> TestResult {
    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let error = finish_dev_client_after_release(Err("guild failed".into()), async {
            Err("cleanup epoch mismatch".into())
        })
        .await
        .err()
        .ok_or("expected failure")?;
        assert_eq!(error.to_string(), "guild failed");
        Ok(())
    })
}

#[cfg(test)]
#[test]
fn dev_client_real_join_stall_after_acceptance_releases_accepted_session() -> TestResult {
    use std::cell::Cell;

    let result = std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    let generated = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
                    let certificate = generated.cert.der().clone();
                    let key = PrivatePkcs8KeyDer::from(generated.signing_key.serialize_der());
                    let mut config = rustls::ServerConfig::builder_with_provider(Arc::new(
                        rustls::crypto::aws_lc_rs::default_provider(),
                    ))
                    .with_protocol_versions(&[&rustls::version::TLS13])?
                    .with_no_client_auth()
                    .with_single_cert(vec![certificate.clone()], key.into())?;
                    config.alpn_protocols = vec![b"oteryn-game/1".to_vec()];
                    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
                    let listener = TcpListener::bind("127.0.0.1:0").await?;
                    let address = listener.local_addr()?;
                    let accepted = v7(10, 1);
                    let server = tokio::spawn(async move {
                        let (tcp, _) = listener.accept().await?;
                        let mut stream = acceptor.accept(tcp).await?;
                        let mut prefix = [0_u8; 4];
                        stream.read_exact(&mut prefix).await?;
                        let mut bootstrap = vec![0_u8; u32::from_be_bytes(prefix) as usize];
                        stream.read_exact(&mut bootstrap).await?;
                        let frame = oteryn_protocol_oteryn::encode_server_accepted(
                            &oteryn_protocol_oteryn::ServerAcceptedValue {
                                game_session_id: oteryn_protocol_oteryn::GameSessionId::decode(
                                    &accepted,
                                )?,
                                world_id: WorldId::decode(&v7(10, 2))?,
                                channel_id: ChannelId::decode(&v7(10, 3))?,
                                connection_generation: 1,
                                current_server_sequence: 0,
                                next_command_id: 1,
                                schema_revision: 1,
                                selected_capabilities: &[],
                            },
                        )?;
                        stream.write_all(&framed(&frame)).await?;
                        tokio::time::sleep(Duration::from_secs(5)).await;
                        Ok::<(), Box<dyn std::error::Error + Send + Sync>>(())
                    });
                    let released = Cell::new(None);
                    let released_ref = &released;
                    let error = enter_dev_client_phase(
                        join_dev_client(oteryn_dev_client::JoinRequest {
                            address,
                            server_name: "localhost",
                            root_certificate: &certificate,
                            schema_revision: 1,
                            character_id: crate::foundation::CharacterId::decode(&v7(10, 4))?,
                            admission_material: b"fixture-grant",
                            client_build_id: "qualification-test",
                            deadline: Duration::from_millis(100),
                        }),
                        |session| async move {
                            released_ref.set(Some(session));
                            Ok(())
                        },
                    )
                    .await
                    .err()
                    .ok_or("expected join failure")?;
                    assert_eq!(released.get(), Some(accepted));
                    assert!(
                        error
                            .to_string()
                            .contains("timed out waiting for SnapshotBegin")
                    );
                    server.abort();
                    Ok(())
                })
        })?
        .join()
        .map_err(|_| "dev-client test thread panicked")?;
    result.map_err(|error| io::Error::other(error.to_string()).into())
}

#[cfg(test)]
#[test]
fn blocked_only_mechanics_are_not_green() {
    let mut results = MechanicResults::default();
    results.blocked.push("dependent by prerequisite".to_owned());
    let error = mechanics_failed(results)
        .err()
        .map(|error| error.to_string());
    assert_eq!(
        error.as_deref(),
        Some("1 blocked: dependent by prerequisite")
    );
}

fn expect_initial_pushes(
    events: &[oteryn_dev_client::SessionEvent],
    expected: &[oteryn_dev_client::SessionEvent],
) -> TestResult {
    use oteryn_dev_client::SessionEvent;
    dev_client_expect("initial push count", &events.len(), &expected.len())?;
    let mut remaining = expected.to_vec();
    for (index, event) in events.iter().enumerate() {
        // Chat and visibility both tick at 250 ms; Serene can publish ambience
        // too. Match owners without inventing a total order between their timers.
        let owner = remaining
            .iter()
            .position(|candidate| {
                std::mem::discriminant(candidate) == std::mem::discriminant(event)
            })
            .ok_or("unexpected or duplicate initial server push")?;
        let mut expected = remaining.remove(owner);
        let sequence = u64::try_from(index)? + 1;
        match &mut expected {
            SessionEvent::Presentation(delta) => delta.server_sequence = sequence,
            SessionEvent::ChatChannelList(delta) => delta.server_sequence = sequence,
            SessionEvent::PartyIcons(delta) => delta.server_sequence = sequence,
            _ => return Err("unexpected bootstrap owner in qualification".into()),
        }
        dev_client_expect("initial negotiated owner delta", event, &expected)?;
    }
    Ok(())
}

async fn dev_client_door_scenario(
    dev_client: &mut oteryn_dev_client::DevClientSession,
    dev_client_snapshot: &oteryn_dev_client::JoinSnapshot,
    dev_client_content_generation: [u8; 32],
    door_placement: &[u8],
    door_revision: u64,
) -> TestResult {
    {
        use oteryn_dev_client::{AppliedDelta, CommandOutcome, SessionEvent, StepOutcome};
        use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectOverlayEntry};
        let icon_push = u64::from(
            dev_client
                .selected_capabilities()
                .contains(&oteryn_protocol_oteryn::party_skull::CAPABILITY_PARTY_SKULL_V1),
        );
        let spatial_baseline = dev_client_snapshot.world_spatial_revision + icon_push;
        let ambient_push = u64::from(
            dev_client
                .selected_capabilities()
                .contains(&oteryn_protocol_oteryn::presentation::CAPABILITY_AMBIENT_SOUND_V1),
        );
        let sequence_base = ambient_push
            + icon_push
            + u64::from(dev_client.selected_capabilities().contains(
                &oteryn_protocol_oteryn::chat::private_channel::CAPABILITY_CHAT_PRIVATE_CHANNEL_V1,
            ));
        dev_client_expect(
            "door scenario numbering",
            &(
                dev_client.next_command_id(),
                dev_client.last_server_sequence(),
            ),
            &(1, sequence_base),
        )?;
        let content_generation = dev_client_content_generation;
        let moved = |command_id: u64, result_sequence: u64, base: u64, x: i32, y: i32| {
            let result_sequence = sequence_base + result_sequence;
            StepOutcome {
                command_id,
                status: CommandStatus::Accepted,
                disposition: StepDisposition::Moved,
                step_wait_ms: 0,
                result_server_sequence: result_sequence,
                world_spatial_delta: Some(AppliedDelta {
                    server_sequence: result_sequence + 1,
                    base_revision: base,
                    new_revision: base + 1,
                    value: WorldSpatialObservation {
                        content_generation,
                        actor_position: ActorPosition { x, y, floor: 0 },
                    },
                }),
                world_object_overlay_delta: None,
                gate_message_id: None,
            }
        };
        let door_entry = |state: &str, revision: u64| WorldObjectOverlayEntry {
            content_generation,
            placement: door_placement.to_vec(),
            state: state.as_bytes().to_vec(),
            revision,
        };
        // A `COMMITTED` use names no domain, so the exchange returns at its result and carries no
        // delta (SESSION-PUSH-1); the door's domain 2 delta arrives through the event path.
        let committed_use = |command_id: u64, result_sequence: u64| CommandOutcome {
            command_id,
            status: CommandStatus::Accepted,
            disposition: UseDisposition::Committed,
            result_server_sequence: sequence_base + result_sequence,
            world_spatial_delta: None,
            world_object_overlay_delta: None,
            gate_message_id: None,
        };
        let door_event = |result_sequence: u64, base: u64, state: &str| {
            SessionEvent::WorldObjectOverlay(AppliedDelta {
                server_sequence: sequence_base + result_sequence + 1,
                base_revision: base,
                new_revision: base + 1,
                value: door_entry(state, base + 1),
            })
        };

        // cmd1: east (0,0) -> (1,0), adjacent to the door cell (1,-1).
        let step_east = dev_client
            .step(StepDirection::East)
            .await
            .map_err(|error| format!("dev client step east: {error}"))?;
        dev_client_expect(
            "step east",
            &step_east,
            &moved(1, 1, spatial_baseline, 1, 0),
        )?;
        dev_client_step_event(dev_client, "step east", &step_east)?;
        // cmd2: USE the door open (expected revision = the joined door revision).
        let use_open = dev_client
            .use_object(door_placement, door_revision)
            .await
            .map_err(|error| format!("dev client use open: {error}"))?;
        dev_client_expect("use open", &use_open, &committed_use(2, 3))?;
        // The door's domain 2 delta (base, new revision, entry) is read idle and asserted from the
        // event path before the next command.
        let open_events = dev_client_door_events(dev_client).await?;
        dev_client_expect(
            "use open door delta",
            &open_events,
            &vec![door_event(
                3,
                door_revision,
                crate::content::accepted::DOOR_OPEN_STATE,
            )],
        )?;
        // cmd3: north (1,0) -> (1,-1), through the now open doorway.
        let step_through = dev_client
            .step(StepDirection::North)
            .await
            .map_err(|error| format!("dev client step through: {error}"))?;
        dev_client_expect(
            "step through",
            &step_through,
            &moved(3, 5, spatial_baseline + 1, 1, -1),
        )?;
        dev_client_step_event(dev_client, "step through", &step_through)?;
        // cmd4: south (1,-1) -> (1,0), out of the doorway.
        let step_out = dev_client
            .step(StepDirection::South)
            .await
            .map_err(|error| format!("dev client step out: {error}"))?;
        dev_client_expect(
            "step out",
            &step_out,
            &moved(4, 7, spatial_baseline + 2, 1, 0),
        )?;
        dev_client_step_event(dev_client, "step out", &step_out)?;
        // cmd5: USE the door closed (expected revision = the revision the open delta reported).
        let use_close = dev_client
            .use_object(door_placement, door_revision + 1)
            .await
            .map_err(|error| format!("dev client use close: {error}"))?;
        dev_client_expect("use close", &use_close, &committed_use(5, 9))?;
        let close_events = dev_client_door_events(dev_client).await?;
        dev_client_expect(
            "use close door delta",
            &close_events,
            &vec![door_event(
                9,
                door_revision + 1,
                crate::content::accepted::DOOR_CLOSED_STATE,
            )],
        )?;

        // The session's own applied state: back at (1,0,0), door closed at revision + 2, every
        // CommandId (1..=5) and ten more server sequences consumed.
        dev_client_expect(
            "final position",
            dev_client.world_spatial(),
            &WorldSpatialObservation {
                content_generation,
                actor_position: ActorPosition {
                    x: 1,
                    y: 0,
                    floor: 0,
                },
            },
        )?;
        dev_client_expect(
            "final door overlay",
            dev_client.world_object_overlay(),
            &[door_entry(
                crate::content::accepted::DOOR_CLOSED_STATE,
                door_revision + 2,
            )][..],
        )?;
        dev_client_expect(
            "final numbering",
            &(
                dev_client.next_command_id(),
                dev_client.last_server_sequence(),
            ),
            &(6, sequence_base + 10),
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod initial_pushes_tests {
    use super::*;
    use oteryn_dev_client::{AppliedDelta, EntityRef, SessionEvent};
    use oteryn_protocol_oteryn::presentation::{PresentationEvent, PresentationEventKind};

    fn expected() -> Vec<SessionEvent> {
        vec![
            SessionEvent::Presentation(AppliedDelta {
                server_sequence: 1,
                base_revision: 0,
                new_revision: 1,
                value: vec![PresentationEvent {
                    decision_ordinal: 1,
                    emission_ordinal: 1,
                    kind: PresentationEventKind::AmbientSound { cue_id: 0 },
                }],
            }),
            SessionEvent::ChatChannelList(AppliedDelta {
                server_sequence: 2,
                base_revision: 1,
                new_revision: 2,
                value: Default::default(),
            }),
            SessionEvent::PartyIcons(AppliedDelta {
                server_sequence: 3,
                base_revision: 1,
                new_revision: 2,
                value: vec![oteryn_protocol_oteryn::party_skull::PartyIcon {
                    entity: EntityRef {
                        identity: [1; 16],
                        generation: 1,
                    },
                    shield: 0,
                    skull: 0,
                }],
            }),
        ]
    }

    fn sequence(event: &mut SessionEvent, value: u64) {
        match event {
            SessionEvent::Presentation(delta) => delta.server_sequence = value,
            SessionEvent::ChatChannelList(delta) => delta.server_sequence = value,
            SessionEvent::PartyIcons(delta) => delta.server_sequence = value,
            _ => {}
        }
    }

    #[test]
    fn initial_pushes_accept_independent_owner_interleavings() -> TestResult {
        let expected = expected();
        for order in [
            [0, 1, 2],
            [1, 0, 2],
            [0, 2, 1],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ] {
            let mut actual: Vec<_> = order
                .into_iter()
                .map(|index| expected[index].clone())
                .collect();
            for (index, event) in actual.iter_mut().enumerate() {
                sequence(event, u64::try_from(index)? + 1);
            }
            expect_initial_pushes(&actual, &expected)?;
        }
        Ok(())
    }

    #[test]
    fn initial_pushes_reject_missing_duplicate_extra_or_corrupt_owner_state() {
        let expected = expected();
        assert!(expect_initial_pushes(&expected[..2], &expected).is_err());
        let mut extra = expected.clone();
        extra.push(expected[0].clone());
        assert!(expect_initial_pushes(&extra, &expected).is_err());
        let mut duplicate = expected.clone();
        duplicate[1] = expected[0].clone();
        sequence(&mut duplicate[1], 2);
        assert!(expect_initial_pushes(&duplicate, &expected).is_err());
        let mut wrong_sequence = expected.clone();
        sequence(&mut wrong_sequence[1], 3);
        assert!(expect_initial_pushes(&wrong_sequence, &expected).is_err());
        let mut wrong_revision = expected.clone();
        if let SessionEvent::ChatChannelList(delta) = &mut wrong_revision[1] {
            delta.base_revision = 0;
        }
        assert!(expect_initial_pushes(&wrong_revision, &expected).is_err());
        let mut wrong_cue = expected.clone();
        if let SessionEvent::Presentation(delta) = &mut wrong_cue[0] {
            delta.value[0].kind = PresentationEventKind::AmbientSound { cue_id: 25 };
        }
        assert!(expect_initial_pushes(&wrong_cue, &expected).is_err());
        let mut wrong_icon = expected.clone();
        if let SessionEvent::PartyIcons(delta) = &mut wrong_icon[2] {
            delta.value[0].shield = 1;
        }
        assert!(expect_initial_pushes(&wrong_icon, &expected).is_err());
    }
}

#[cfg(test)]
#[test]
fn dev_client_join_failure_after_server_accepted_releases_retained_id_without_lookup() -> TestResult
{
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let accepted = v7(10, 1);
        let released = Cell::new(None);
        let released_ref = &released;
        let error = enter_dev_client_phase(
            async {
                JoinAttempt::<()> {
                    accepted_session: Some(accepted),
                    outcome: Err("join snapshot failed".into()),
                }
            },
            |session| async move {
                released_ref.set(Some(session));
                Err("release failed".into())
            },
        )
        .await
        .err()
        .ok_or("expected join failure")?;
        assert_eq!(released.get(), Some(accepted));
        assert_eq!(error.to_string(), "join snapshot failed");
        Ok(())
    })
}

#[cfg(test)]
#[test]
fn dev_client_join_failure_before_server_accepted_does_not_release() -> TestResult {
    use std::cell::Cell;

    let runtime = tokio::runtime::Builder::new_current_thread().build()?;
    runtime.block_on(async {
        let releases = Cell::new(0_u8);
        let error = enter_dev_client_phase(
            async {
                JoinAttempt::<()> {
                    accepted_session: None,
                    outcome: Err("server acceptance timed out".into()),
                }
            },
            |_| async {
                releases.set(releases.get() + 1);
                Ok(())
            },
        )
        .await
        .err()
        .ok_or("expected join failure")?;
        assert_eq!(releases.get(), 0);
        assert_eq!(error.to_string(), "server acceptance timed out");
        Ok(())
    })
}
