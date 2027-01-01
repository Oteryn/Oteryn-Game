//! One node process with two `[[channels]]`, from its launch authorization to its clean stop.
use super::*;
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, debug, id};
use crate::durability::content_activation::ContentActivationRequest;
use crate::durability::runtime_scope_assignment::{
    AssignmentCommand, AssignmentOutcome, AssignmentPredecessor, AssignmentRequest, ControlActor,
    NodeRegistrationFact, OperationKey,
};
use std::os::unix::fs::PermissionsExt;

/// The operator has this time, and the stop as much again.
const LIMIT: Duration = Duration::from_secs(120);

#[test]
fn one_node_boots_serves_and_stops_two_channels_postgres() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || -> Result<(), String> {
            fixture::runtime()
                .map_err(debug)?
                .block_on(async {
                    let h =
                        Harness::create_with_admission_seed(admin, "two_channel_boot", true, false)
                            .await?;
                    let result = scenario(&h).await;
                    h.cleanup().await?;
                    result
                })
                .map_err(debug)
        })?
        .join()
        .map_err(|_| "two Channel boot scenario panicked")?
        .map_err(Into::into)
}

async fn scenario(h: &Harness) -> TestResult {
    let first = fixture::scope()?;
    let world = first.world_id();
    let mut other = *first.channel_id().ok_or("Channel scope")?.as_bytes();
    other[15] ^= 0x80;
    let second = RuntimeScopeRefV1::channel(world, ChannelId::decode(&other).map_err(debug)?);

    let sockets = tempfile::tempdir()?;
    std::fs::set_permissions(sockets.path(), std::fs::Permissions::from_mode(0o700))?;
    let ports = free_ports()?;
    let config = node_config(h, [first, second], ports, sockets.path())?;
    let material = material(h, config).await?;
    issue_content(h, [first, second]).await?;

    // The node has its own database root, as its process has.
    let root = DurabilityRoot::connect_test_runtime(&h.database.url)?;
    assert!(root.maintain_ready_once().await?);
    let stop_maintenance = CancellationToken::new();
    let maintenance = {
        let (root, stop) = (root.clone(), stop_maintenance.clone());
        oteryn_task_supervisor::spawn_supervised_with_heartbeat(
            "two_channel_boot_maintenance",
            None,
            move |heartbeat| maintain(root, stop, heartbeat),
        )
    };
    let stop = CancellationToken::new();
    let node = async {
        let served = boot_and_serve(&root, &material, None, None, &stop).await;
        // Whatever ends the node ends the wait of the operator.
        stop.cancel();
        served
    };
    let operator = async {
        let checked = first_of_stop(
            &stop,
            tokio::time::timeout(LIMIT, async {
                assign_to_booting_node(h, first, second).await?;
                serving(h, first, ports).await
            }),
        )
        .await;
        stop.cancel();
        checked
    };
    let ended = tokio::time::timeout(LIMIT * 2, async { tokio::join!(node, operator) }).await;
    let (served, checked) = ended.map_err(|_| "the node did not stop in time")?;
    stop_maintenance.cancel();
    maintenance.await?;
    served.map_err(debug)?;
    checked?;

    assert_eq!(ready_channels(h).await?, 0, "a clean stop withdraws both");
    Ok(())
}

/// The result of the operator, or an error when the node ended before it.
async fn first_of_stop(
    stop: &CancellationToken,
    operator: impl Future<Output = Result<TestResult, tokio::time::error::Elapsed>>,
) -> TestResult {
    match first(operator, stop.cancelled()).await {
        Some(Ok(checked)) => checked,
        Some(Err(_)) => Err("the node did not serve both Channels in time".into()),
        None => Err("the node ended before both Channels served".into()),
    }
}

fn free_ports() -> TestResult<[u16; 2]> {
    let held = [
        std::net::TcpListener::bind("127.0.0.1:0")?,
        std::net::TcpListener::bind("127.0.0.1:0")?,
    ];
    Ok([held[0].local_addr()?.port(), held[1].local_addr()?.port()])
}

fn channel_text(scope: RuntimeScopeRefV1) -> TestResult<String> {
    Ok(uuid_text(
        scope.channel_id().ok_or("Channel scope")?.as_bytes(),
    ))
}

fn node_config(
    h: &Harness,
    scopes: [RuntimeScopeRefV1; 2],
    ports: [u16; 2],
    sockets: &Path,
) -> TestResult<NodeConfig> {
    let document = format!(
        "{}\n[[channels]]\nchannel_id = \"{}\"\naddress = \"127.0.0.1:{}\"\n\
         route_revision = \"route-2\"\npreproduction_actor_capacity = 131072\n",
        super::super::config::tests::NODE,
        channel_text(scopes[1])?,
        ports[1],
    );
    let mut config = NodeConfig::parse(document.as_bytes())?;
    config.listener.address = ([127, 0, 0, 1], ports[0]).into();
    config.scope.world_id = uuid_text(scopes[0].world_id().as_bytes());
    config.scope.channel_id = channel_text(scopes[0])?;
    config.scope.assignment_wait_ms = 60_000;
    config.character.fence_directory = h.recovery_directory().to_owned();
    config.control.socket_path = sockets.join("control.sock");
    config.readiness.source_authority = "game-runtime-publisher".into();
    Ok(config)
}

/// The launch and fresh-store authorizations of this node, issued as an operator issues them.
async fn material(h: &Harness, config: NodeConfig) -> TestResult<Material> {
    let mut material = public_house_catalogue::tests::node_material(config)?;
    let leaves: Vec<_> = material.platform_client_leaves.iter().collect();
    let further = channel_set::load(
        &material.config,
        &material.config.channels[0],
        (&material.gameplay_chain, &material.gameplay_key),
        &leaves,
        effective_uid(),
    )
    .map_err(debug)?;
    material.further.push(further);

    let secret = [77_u8; 32];
    material.launch = LaunchAuthorizationFile {
        version: 1,
        secret: hex(&secret),
        launch_binding: "two-channel-boot".into(),
        supersedes: None,
    };
    h.root
        .issue_node_bootstrap_authorization(
            &BootstrapSecret::from_bytes(secret),
            &LaunchBinding::new(&material.launch.launch_binding).map_err(debug)?,
            None,
        )
        .await
        .map_err(debug)?;

    let source = material.config.platform.source_authority.clone();
    let file = S2AuthorizationFile {
        version: 1,
        namespace: "store:two-channel-boot".into(),
        authorization: "owner:approved".into(),
        source_authority: source.clone(),
        initialized_at: 10,
        descriptor_revision: 1,
        installed_at: 10,
        descriptor_facts: hex(&[1]),
    };
    let (provenance, descriptor) = s2_parts(&file).map_err(debug)?;
    assert!(
        h.root
            .record_native_source_descriptor_issuance(&source, descriptor.clone(), Some(provenance))
            .await
            .map_err(debug)?
    );
    material.descriptor = descriptor;
    material.s2 = Some(file);
    Ok(material)
}

async fn issue_content(h: &Harness, scopes: [RuntimeScopeRefV1; 2]) -> TestResult {
    let room = crate::content::qualify_native_entry_room(scopes[0].world_id()).map_err(debug)?;
    for scope in scopes {
        grant(h, scope, 4).await?;
        assert!(
            h.root
                .record_content_activation(&ContentActivationRequest {
                    world_id: scope.world_id(),
                    channel_id: scope.channel_id().ok_or("Channel scope")?,
                    activation_sequence: 1,
                    previous_sequence: None,
                    server_artifact_digest: room.compiled().server_digest(),
                    client_artifact_digest: room.compiled().client_digest(),
                    frame_binding_digest: room.frame_binding().digest(),
                })
                .await?
        );
    }
    Ok(())
}

async fn grant(h: &Harness, scope: RuntimeScopeRefV1, operation: i16) -> TestResult {
    sqlx::query(
        "INSERT INTO game_control_scope_grants (control_role, world_id, channel_id, operation) \
         VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, $3)",
    )
    .bind(scope.world_id().as_bytes().as_slice())
    .bind(
        scope
            .channel_id()
            .ok_or("Channel scope")?
            .as_bytes()
            .as_slice(),
    )
    .bind(operation)
    .execute(&h.pool)
    .await?;
    Ok(())
}

/// The first Channel moves from the node of the fixture to the booting one, the second is new.
async fn assign_to_booting_node(
    h: &Harness,
    first: RuntimeScopeRefV1,
    second: RuntimeScopeRefV1,
) -> TestResult {
    grant(h, second, 1).await?;
    let target = loop {
        let registered: Option<(Vec<u8>, String)> = sqlx::query_as(
            "SELECT decode(replace(node_id::text,'-',''),'hex'), registration_revision::text \
               FROM game_node_registrations WHERE launch_binding = 'two-channel-boot'",
        )
        .fetch_optional(&h.pool)
        .await?;
        if let Some((node, revision)) = registered {
            let node = NodeId::decode(&node).map_err(debug)?;
            break NodeRegistrationFact::new(node, revision.parse()?);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let held = h
        .root
        .read_runtime_scope_assignment(first)
        .await
        .map_err(debug)?
        .ok_or("the fixture node holds the first Channel")?;
    let commands = [
        AssignmentCommand::Replace {
            scope: first,
            predecessor: AssignmentPredecessor {
                ownership_generation: held.ownership_generation,
                source_revision: held.source_revision,
                runtime_guard_publication_revision: None,
            },
            target,
        },
        AssignmentCommand::Assign {
            scope: second,
            target,
        },
    ];
    for (key, command) in (90_u8..).zip(commands) {
        let assigned = h
            .writer
            .submit(&AssignmentRequest {
                operation_key: OperationKey::from_bytes([key; 32]),
                actor: ControlActor::new("oteryn_test_admin").map_err(debug)?,
                command,
            })
            .await
            .map_err(debug)?;
        assert!(
            matches!(assigned, AssignmentOutcome::Committed(_)),
            "{assigned:?}"
        );
    }
    Ok(())
}

async fn ready_channels(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_durability_admission_runtime_guards WHERE ready",
    )
    .fetch_one(&h.pool)
    .await?)
}

async fn serving(h: &Harness, scope: RuntimeScopeRefV1, ports: [u16; 2]) -> TestResult {
    while ready_channels(h).await? != 2 {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for port in ports {
        tokio::net::TcpStream::connect(("127.0.0.1", port)).await?;
    }
    one_character_has_one_place(h, scope).await
}

/// Only the rule of the database: one guard row for each Character, whichever Channel admits it.
/// `a_player_switches_between_two_channels_of_one_node_postgres` moves a live player.
async fn one_character_has_one_place(h: &Harness, scope: RuntimeScopeRefV1) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query(
        "INSERT INTO game_durability_reconnect_sessions(\
           game_session_id,account_id,character_id,world_id,runtime_scope_kind,\
           runtime_scope_world_id,runtime_scope_channel_id,control_loss_epoch,\
           original_grace_deadline,predecessor_generation,character_lease_generation,\
           scope_ownership_generation,current_generation,current_transport_ref,session_state) \
         VALUES (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
           encode($4,'hex')::uuid,1,encode($4,'hex')::uuid,encode($5,'hex')::uuid,\
           1,999999,1,1,2,1,$6,1)",
    )
    .bind(id(61).as_slice())
    .bind(id(40).as_slice())
    .bind(id(fixture::CHARACTER).as_slice())
    .bind(id(fixture::WORLD).as_slice())
    .bind(
        scope
            .channel_id()
            .ok_or("Channel scope")?
            .as_bytes()
            .as_slice(),
    )
    .bind([9_u8; 16].as_slice())
    .execute(&mut *tx)
    .await?;
    for (session, admitted) in [(61_u8, true), (62, false)] {
        let guard = sqlx::query(
            "INSERT INTO game_durability_admission_character_guards VALUES \
             (encode($1,'hex')::uuid,encode($2,'hex')::uuid,encode($3,'hex')::uuid,\
              true,1,encode($4,'hex')::uuid,1,'test',1,'character-current',1,0,'{}')",
        )
        .bind(id(fixture::CHARACTER).as_slice())
        .bind(id(40).as_slice())
        .bind(id(fixture::WORLD).as_slice())
        .bind(id(session).as_slice())
        .execute(&mut *tx)
        .await;
        match guard {
            Ok(_) => assert!(admitted, "a second place for one Character"),
            Err(sqlx::Error::Database(error)) => {
                assert!(!admitted && error.is_unique_violation(), "{error}");
            }
            Err(error) => return Err(error.into()),
        }
    }
    tx.rollback().await?;
    Ok(())
}
