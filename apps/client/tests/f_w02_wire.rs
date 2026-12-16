use oteryn_client_ui::boss_encounter::{BossEncounterPanel, Intent, apply_result, request};
use oteryn_protocol_oteryn as wire;
use oteryn_protocol_oteryn::activity_scope::{ActivityScope, ActivityScopeSnapshot};
use oteryn_session::{Admission, Session, SessionEvent, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;
const BOSS: &str = "oteryn:boss.outburst";
const CAPABILITY: u32 = wire::boss_encounter::CAPABILITY_BOSS_ENCOUNTER_V1;
const DEADLINE: Duration = Duration::from_secs(5);
// BossActivityReply { status: refused, reason: PartyCount }.
const PARTY_COUNT: &[u8] = &[8, 2, 32, 10];

#[test]
fn f_w02_group_members_adopt_each_barrier_once_and_see_precise_party_refusal() -> Result<(), Error>
{
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?;
            runtime.block_on(async {
                let (leader, member) =
                    tokio::try_join!(member_flow(10, true), member_flow(20, false))?;
                assert_eq!(leader.scope, member.scope);
                assert_eq!(leader.handoff, member.handoff);
                assert_ne!(leader.session, member.session);
                Ok(())
            })
        })?
        .join()
        .map_err(|_| "W02 wire fixture thread panicked")?
}

async fn member_flow(marker: u8, leader: bool) -> Result<ActivityScopeSnapshot, Error> {
    let (client, mut peer) = tokio::io::duplex(16_384);
    let (entered_seen, wait_for_entry) = tokio::sync::oneshot::channel();
    let (returned_seen, wait_for_return) = tokio::sync::oneshot::channel();
    let entered = receipt(marker, marker + 1, 2, false);
    let returned = receipt(marker + 1, marker + 2, 3, true);
    let server = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(marker))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: &[CAPABILITY],
            })?,
        )
        .await?;
        snapshot(&mut peer, 1, 1, None, 100).await?;
        if leader {
            reply(
                &mut peer,
                1,
                marker,
                1,
                2,
                wire::boss_encounter::COMMAND_TYPE_BOSS_LEVER,
                wire::CommandStatus::Rejected,
                PARTY_COUNT,
            )
            .await?;
            reply(
                &mut peer,
                1,
                marker,
                2,
                3,
                wire::boss_encounter::COMMAND_TYPE_BOSS_LEVER,
                wire::CommandStatus::Accepted,
                &accepted(entered.handoff, true),
            )
            .await?;
        }
        barrier(&mut peer, 1, if leader { 4 } else { 2 }, &entered, 200).await?;
        wait_for_entry.await?;
        if leader {
            reply(
                &mut peer,
                2,
                marker + 1,
                1,
                1,
                wire::boss_encounter::COMMAND_TYPE_BOSS_TIMEOUT,
                wire::CommandStatus::Accepted,
                &accepted(returned.handoff, false),
            )
            .await?;
        }
        barrier(&mut peer, 2, if leader { 2 } else { 1 }, &returned, 100).await?;
        wait_for_return.await?;
        Ok::<(), Error>(())
    };
    let drive = async {
        let mut session = Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(marker + 30))?,
                admission_material: b"w02 group fixture",
                client_build_id: "oteryn-client/test",
                supported_capabilities: &[CAPABILITY],
                deadline: DEADLINE,
            },
        )
        .await?;
        let mut panel = BossEncounterPanel {
            selected: true,
            ..BossEncounterPanel::default()
        };
        panel.fields[0] = BOSS.into();
        if leader {
            assert_eq!(
                perform(&mut session, &mut panel, Intent::Enter).await?,
                wire::CommandStatus::Rejected
            );
            assert_eq!(
                panel.summary,
                "The party does not meet this encounter's size requirement."
            );
            assert_eq!(panel.feedback, Some("The server refused the boss request"));
            assert_eq!(
                session.join_snapshot().game_session_id.as_bytes(),
                &id(marker)
            );
            assert!(session.activity_scope().is_none());
            assert_eq!(
                perform(&mut session, &mut panel, Intent::Enter).await?,
                wire::CommandStatus::Accepted
            );
            assert_eq!(panel.summary, "Boss entry accepted. Deadline: 123");
        }
        assert_switch(&mut session, &entered, 200).await?;
        entered_seen
            .send(())
            .map_err(|_| "entry fixture peer ended")?;
        if leader {
            assert_eq!(
                perform(&mut session, &mut panel, Intent::Timeout).await?,
                wire::CommandStatus::Accepted
            );
            assert_eq!(panel.summary, "Boss return accepted");
        }
        assert_switch(&mut session, &returned, 100).await?;
        returned_seen
            .send(())
            .map_err(|_| "return fixture peer ended")?;
        Ok::<_, Error>(entered.clone())
    };
    let ((), receipt) =
        tokio::time::timeout(DEADLINE, async { tokio::try_join!(server, drive) }).await??;
    Ok(receipt)
}

async fn perform(
    session: &mut Session<DuplexStream>,
    panel: &mut BossEncounterPanel,
    intent: Intent,
) -> Result<wire::CommandStatus, Error> {
    let command = request(panel, intent).ok_or("boss panel did not issue intent")?;
    let result = session
        .gated_command(command.capability, command.kind, &command.payload)
        .await?;
    assert!(apply_result(panel, &result));
    Ok(result.status)
}

async fn assert_switch(
    session: &mut Session<DuplexStream>,
    receipt: &ActivityScopeSnapshot,
    x: i32,
) -> Result<(), Error> {
    let events = session.wait_for_events(DEADLINE).await?;
    let mut scopes = events.iter().filter_map(|event| {
        if let SessionEvent::GatedSnapshotReplaced(delta) = event {
            (delta.value.domain_id == 99).then_some(delta.value.payload.as_slice())
        } else {
            None
        }
    });
    let scope =
        wire::activity_scope::decode_activity_scope(scopes.next().ok_or("missing scope event")?)
            .map_err(|error| format!("{error:?}"))?;
    assert_eq!(&scope, receipt);
    assert_eq!(
        scopes.next(),
        None,
        "destination projection must not switch a second time"
    );
    assert_eq!(session.activity_scope(), Some(receipt));
    assert_eq!(
        session.join_snapshot().game_session_id.as_bytes(),
        &receipt.session
    );
    assert_eq!(session.join_snapshot().world_spatial.actor_position.x, x);
    assert_eq!(session.next_command_id(), 1);
    Ok(())
}

fn id(marker: u8) -> [u8; 16] {
    let mut value = [marker; 16];
    value[6] = 0x70;
    value[8] = 0x80;
    value
}

fn receipt(source: u8, destination: u8, generation: u64, returning: bool) -> ActivityScopeSnapshot {
    ActivityScopeSnapshot {
        handoff: id(if returning { 8 } else { 9 }),
        source_session: id(source),
        session: id(destination),
        scope: if returning {
            ActivityScope::Channel {
                world: id(2),
                channel: id(3),
            }
        } else {
            ActivityScope::Instance {
                world: id(2),
                instance: id(5),
            }
        },
        scope_generation: 1,
        connection_generation: generation,
        lease_generation: generation,
        selection: vec![CAPABILITY],
        requires_ack: false,
    }
}

fn accepted(handoff: [u8; 16], entry: bool) -> Vec<u8> {
    let mut payload = vec![8, 1, 18, 16];
    payload.extend(handoff);
    if entry {
        payload.extend([24, 123]);
    }
    payload
}

#[allow(
    clippy::too_many_arguments,
    reason = "wire command and result correlations"
)]
async fn reply(
    peer: &mut DuplexStream,
    generation: u64,
    session: u8,
    command_id: u64,
    sequence: u64,
    kind: u32,
    status: wire::CommandStatus,
    payload: &[u8],
) -> Result<(), Error> {
    let inbound = read_frame(peer).await?;
    let envelope = wire::decode_wire_envelope(&inbound)?;
    let command = envelope.client_command(generation)?;
    assert_eq!(
        (command.command_id, command.command_type),
        (command_id, kind)
    );
    // Every ordinary command, including the first-generation lever pulls, names the
    // currently admitted GameSession.
    let bound_session = id(session);
    assert_eq!(
        envelope.client_command_session_id()?,
        Some(bound_session.as_slice())
    );
    assert_eq!(
        wire::boss_encounter::decode_boss_key(command.payload)
            .map_err(|error| format!("{error:?}"))?
            .boss_key,
        BOSS
    );
    write_frame(
        peer,
        &wire::encode_command_result(generation, sequence, command_id, status, payload)?,
    )
    .await?;
    Ok(())
}

async fn barrier(
    peer: &mut DuplexStream,
    source_generation: u64,
    sequence: u64,
    receipt: &ActivityScopeSnapshot,
    x: i32,
) -> Result<(), Error> {
    let payload = wire::activity_scope::encode_activity_scope(receipt)
        .map_err(|error| format!("{error:?}"))?;
    for frame in
        wire::encode_single_chunk_snapshot(source_generation, 2, sequence, &[domain(99, &payload)])?
    {
        write_frame(peer, &frame).await?;
    }
    snapshot(peer, receipt.connection_generation, 0, Some(&payload), x).await
}

fn domain(domain_id: u32, payload: &[u8]) -> wire::DomainSnapshot<'_> {
    wire::DomainSnapshot {
        domain_id,
        revision: 1,
        snapshot_type: 1,
        payload,
    }
}

async fn snapshot(
    peer: &mut DuplexStream,
    generation: u64,
    sequence: u64,
    scope: Option<&[u8]>,
    x: i32,
) -> Result<(), Error> {
    let spatial =
        wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
            content_generation: [0x11; 32],
            actor_position: wire::world_spatial::ActorPosition {
                x,
                y: 200,
                floor: 0,
            },
        });
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    let mut domains = vec![domain(1, &spatial), domain(2, &overlay)];
    if let Some(scope) = scope {
        domains.push(domain(99, scope));
    }
    for frame in wire::encode_single_chunk_snapshot(generation, 1, sequence, &domains)? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}
