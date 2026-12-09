use super::{Checked, Error, PlayLink, play_channel, ready, run_session};
use crate::play::FeatureForm;
use oteryn_session::{
    Admission, Session, guild, property_services::guildhall, read_frame, test_support::wire,
    write_frame,
};
use std::time::Duration;
use tokio::io::DuplexStream;

const CAPABILITIES: &[u32] = &[
    guild::CAPABILITY_GUILD_V1,
    wire::house::CAPABILITY_HOUSE_V1,
    guildhall::CAPABILITY_GUILDHALL_V1,
];

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit(capabilities: &[u32]) -> Result<(Session<DuplexStream>, DuplexStream), Error> {
    let (client, mut peer) = tokio::io::duplex(256 * 1024);
    let admission = Session::admit(
        client,
        Admission {
            appearance_items: None,
            schema_revision: 1,
            character_id: wire::CharacterId::decode(&id(4))?,
            admission_material: b"grant",
            client_build_id: "guildhall-roster-test",
            supported_capabilities: oteryn_session::CLIENT_SUPPORTED_CAPABILITIES,
            deadline: Duration::from_secs(3),
        },
    );
    let bootstrap = async {
        read_frame(&mut peer).await?;
        write_frame(
            &mut peer,
            &wire::encode_server_accepted(&wire::ServerAcceptedValue {
                game_session_id: wire::GameSessionId::decode(&id(1))?,
                world_id: wire::WorldId::decode(&id(2))?,
                channel_id: wire::ChannelId::decode(&id(3))?,
                connection_generation: 1,
                current_server_sequence: 0,
                next_command_id: 1,
                schema_revision: 1,
                selected_capabilities: capabilities,
            })?,
        )
        .await?;
        let spatial = wire::world_spatial::encode_world_spatial(
            &wire::world_spatial::WorldSpatialObservation {
                content_generation: [17; 32],
                actor_position: wire::world_spatial::ActorPosition {
                    x: 100,
                    y: 0,
                    floor: 0,
                },
            },
        );
        let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[]).checked()?;
        let domains = [
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial,
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
        ];
        for frame in wire::encode_single_chunk_snapshot(1, 1, 0, &domains)? {
            write_frame(&mut peer, &frame).await?;
        }
        Ok::<(), Error>(())
    };
    let (session, joined) = tokio::join!(admission, bootstrap);
    joined?;
    Ok((session?, peer))
}

async fn exchange(
    peer: &mut DuplexStream,
    kind: u32,
    expected: &[u8],
    reply: &[u8],
) -> Result<(), Error> {
    let frame = tokio::time::timeout(Duration::from_secs(3), read_frame(peer))
        .await
        .map_err(|_| format!("timed out reading command {kind} for payload {expected:?}"))??;
    let envelope = wire::decode_wire_envelope(&frame)?;
    let command = envelope.client_command(1)?;
    assert_eq!(command.command_type, kind);
    assert_eq!(command.payload, expected);
    let answer = wire::encode_command_result(
        1,
        command.command_id,
        command.command_id,
        wire::CommandStatus::Accepted,
        reply,
    )?;
    write_frame(peer, &answer).await?;
    Ok(())
}

async fn guild_refresh(peer: &mut DuplexStream, revision: u64, rank: u8) -> Result<(), Error> {
    let guild_id = id(5);
    let mut members = [
        (4, "Founder", rank),
        (6, "Aurelia", if rank == 1 { 2 } else { 1 }),
        (7, "Berenike", 2),
        (8, "Member", 3),
    ]
    .map(|(character, name, level)| guild::GuildMember {
        character: id(character),
        name: name.into(),
        level,
        title: String::new(),
        channel: None,
    });
    members.sort_by_key(|member| (member.level, member.character));
    for (request, reply) in [
        (
            guild::GuildQuery::Own,
            guild::GuildQueryResult::Own(Some(guild::GuildSummary {
                guild: guild_id,
                name: "Knights".into(),
                state: 1,
                revision,
                own_rank: rank,
                title: String::new(),
                message: String::new(),
                ranks: vec!["Leader".into(), "Vice Leader".into(), "Member".into()],
            })),
        ),
        (
            guild::GuildQuery::Invitations,
            guild::GuildQueryResult::Invitations(vec![]),
        ),
        (
            guild::GuildQuery::Roster {
                guild: guild_id,
                after: None,
            },
            guild::GuildQueryResult::Roster {
                guild: guild_id,
                revision,
                members: members.to_vec(),
                next: None,
            },
        ),
    ] {
        exchange(
            peer,
            guild::COMMAND_TYPE_GUILD_QUERY,
            &guild::encode_guild_query(&request).checked()?,
            &guild::encode_guild_query_result(&reply).checked()?,
        )
        .await?;
    }
    Ok(())
}

fn form(link: &PlayLink, title: &str) -> Result<FeatureForm, Error> {
    FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(link) == title)
        .ok_or_else(|| format!("form not registered: {title}").into())
}

fn click(link: &PlayLink, form: FeatureForm, label: &str) -> Result<(), Error> {
    let view = link.feature_form_view(form);
    let action = view
        .buttons
        .iter()
        .position(|button| *button == label)
        .ok_or_else(|| format!("button not available: {label}"))?;
    link.feature_form_submit(form, action, vec![]);
    Ok(())
}

async fn wait_for_guild(link: &PlayLink) {
    while link.guild_panel().pending {
        tokio::task::yield_now().await;
    }
}

async fn transfer(
    peer: &mut DuplexStream,
    revision: u64,
    successor: u8,
    code: u8,
) -> Result<(), Error> {
    let request = guildhall::GuildhallLeadershipIntent {
        guild: id(5),
        successor: id(successor),
        expected_revision: revision,
    };
    let reply = guildhall::GuildIntentResult {
        guild: request.guild,
        code,
        revision: Some(revision + 1),
    };
    exchange(
        peer,
        guildhall::COMMAND_TYPE_GUILDHALL_LEADERSHIP,
        &guildhall::encode_guildhall_leadership(request).checked()?,
        &guildhall::encode_guild_intent_result(&reply).checked()?,
    )
    .await
}

pub(super) async fn scenario() -> Result<(), Error> {
    let (session, mut peer) = admit(CAPABILITIES).await?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    ready(&link).await?;
    while !link.guild_panel().selected {
        tokio::task::yield_now().await;
    }
    link.open_guild();
    assert!(link.guild_panel().pending);
    guild_refresh(&mut peer, 23, 1).await?;
    wait_for_guild(&link).await;

    link.guildhall_open();
    let leadership = form(&link, "Guildhall leadership")?;
    let view = link.feature_form_view(leadership);
    assert!(view.open);
    assert!(
        view.labels.is_empty(),
        "leadership should have no typed fields"
    );
    assert!(view.fields.is_empty());
    assert!(view.text.contains("Aurelia") && view.text.contains("Berenike"));
    assert!(!view.text.contains("Founder") && !view.text.contains("Member"));
    let guild_form = form(&link, "Guild")?;
    assert!(
        link.feature_form_view(guild_form)
            .text
            .lines()
            .any(|line| line == "Rank: Leader")
    );

    click(&link, leadership, "Next successor")?;
    click(&link, leadership, "Next successor")?;
    assert!(
        link.feature_form_view(leadership)
            .text
            .contains("Successor: Berenike")
    );
    click(&link, leadership, "Transfer")?;
    transfer(&mut peer, 23, 7, 13).await?;
    guild_refresh(&mut peer, 25, 1).await?;
    wait_for_guild(&link).await;
    assert!(
        link.guildhall_panel()
            .feedback
            .contains("stale guild revision")
    );
    assert_eq!(link.guild_panel().own.map(|own| own.revision), Some(25));

    click(&link, leadership, "Transfer")?;
    assert!(
        !link.guildhall_panel().pending,
        "a refresh must clear the previous choice"
    );
    click(&link, leadership, "Next successor")?;
    click(&link, leadership, "Transfer")?;
    transfer(&mut peer, 25, 6, 1).await?;
    guild_refresh(&mut peer, 26, 2).await?;
    wait_for_guild(&link).await;
    assert!(link.guildhall_panel().summary.contains("26"));

    // Use the native Guild action to render a final-rank member through the same session.
    click(&link, guild_form, "Refresh")?;
    guild_refresh(&mut peer, 27, 3).await?;
    wait_for_guild(&link).await;
    assert!(
        link.feature_form_view(guild_form)
            .text
            .lines()
            .any(|line| line == "Rank: Member")
    );
    assert!(
        !link
            .feature_form_view(leadership)
            .text
            .contains("Successor: Aurelia")
    );
    drop(peer);
    drop(link);
    task.await?;
    Ok::<(), Error>(())
}

#[test]
fn s6nsb_guildhall_authority_refusal_replaces_previous_transfer_summary() -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), authority_refusal()).await?
                })
        })?
        .join()
        .map_err(|_| "guildhall authority scenario thread failed")?
}

async fn authority_refusal() -> Result<(), Error> {
    use oteryn_protocol_oteryn::refusal_detail::{RefusalDetail, append_command_refusal_detail};
    for detail in [true, false] {
        let mut caps = CAPABILITIES.to_vec();
        if detail {
            caps.extend([66, 744]);
            caps.sort_unstable();
        }
        let (session, mut peer) = admit(&caps).await?;
        let (link, commands, outbox) = play_channel();
        let task = tokio::spawn(run_session(session, commands, outbox));
        ready(&link).await?;
        link.guildhall_open();
        guild_refresh(&mut peer, 23, 1).await?;
        wait_for_guild(&link).await;
        let leadership = form(&link, "Guildhall leadership")?;

        click(&link, leadership, "Next successor")?;
        click(&link, leadership, "Transfer")?;
        transfer(&mut peer, 23, 6, 1).await?;
        // Leadership returned to this character before the roster refresh.
        guild_refresh(&mut peer, 25, 1).await?;
        wait_for_guild(&link).await;
        assert!(
            link.feature_form_view(leadership)
                .text
                .contains("Leadership transferred")
        );

        click(&link, leadership, "Next successor")?;
        click(&link, leadership, "Transfer")?;
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        assert_eq!(
            command.command_type,
            guildhall::COMMAND_TYPE_GUILDHALL_LEADERSHIP
        );
        assert_eq!(
            guildhall::decode_guildhall_leadership(command.payload)
                .checked()?
                .expected_revision,
            25
        );
        let reason = RefusalDetail::AuthorityChanged;
        let mut payload = Vec::new();
        append_command_refusal_detail(&mut payload, &caps, reason);
        write_frame(
            &mut peer,
            &wire::encode_command_result(
                1,
                command.command_id,
                command.command_id,
                wire::CommandStatus::Rejected,
                &payload,
            )?,
        )
        .await?;
        guild_refresh(&mut peer, 26, 3).await?;
        wait_for_guild(&link).await;
        let text = link.feature_form_view(leadership).text;
        assert!(
            text.contains(if detail {
                reason.reference_message()
            } else {
                "The server refused the request"
            }),
            "{text}"
        );
        assert_eq!(text.contains("Leadership transferred"), !detail, "{text}");
        drop(link);
        task.await?;
    }
    Ok::<(), Error>(())
}
