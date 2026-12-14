use oteryn_client::play::{PlayView, play_channel, run_session};
use oteryn_protocol_oteryn as wire;
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn id(marker: u8) -> [u8; 16] {
    let mut id = [marker; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    id
}

fn spatial() -> Vec<u8> {
    wire::world_spatial::encode_world_spatial(&wire::world_spatial::WorldSpatialObservation {
        content_generation: [0x11; 32],
        actor_position: wire::world_spatial::ActorPosition {
            x: 100,
            y: 200,
            floor: 0,
        },
    })
}

async fn admit_peer(
    peer: &mut DuplexStream,
    caps: &[u32],
    extra: wire::DomainSnapshot<'_>,
) -> Result<(), Error> {
    read_frame(peer).await?;
    write_frame(
        peer,
        &wire::encode_server_accepted(&wire::ServerAcceptedValue {
            game_session_id: wire::GameSessionId::decode(&id(1))?,
            world_id: wire::WorldId::decode(&id(2))?,
            channel_id: wire::ChannelId::decode(&id(3))?,
            connection_generation: 1,
            current_server_sequence: 0,
            next_command_id: 1,
            schema_revision: 1,
            selected_capabilities: caps,
        })?,
    )
    .await?;
    let overlay = wire::world_object::encode_world_object_overlay_snapshot(&[])
        .map_err(|error| format!("{error:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        1,
        &[
            wire::DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 1,
                payload: &spatial(),
            },
            wire::DomainSnapshot {
                domain_id: 2,
                revision: 1,
                snapshot_type: 1,
                payload: &overlay,
            },
            extra,
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn admit(
    client: DuplexStream,
    peer: &mut DuplexStream,
    caps: &[u32],
    extra: wire::DomainSnapshot<'_>,
) -> Result<Session<DuplexStream>, Error> {
    let (admission, session) = tokio::join!(
        admit_peer(peer, caps, extra),
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"publication",
                client_build_id: "c11-hud-replay",
                supported_capabilities: caps,
                deadline: Duration::from_secs(5),
            }
        )
    );
    admission?;
    Ok(session?)
}

#[test]
fn framed_harmony_fill_spend_serene_break_and_battle_instinct_expiry_update_hud()
-> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| -> Result<(), Error> {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(tokio_case())
        })?
        .join()
        .map_err(|_| "C11 wire replay thread failed")?
}

async fn tokio_case() -> Result<(), Error> {
    use wire::actor_spell as vitals;
    use wire::battle_instinct_status::{
        BattleInstinctStatus, CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
        COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY,
    };
    use wire::skill_display::{
        CAPABILITY_SKILL_DISPLAY_V1, COMMAND_TYPE_SKILL_DISPLAY_QUERY, SkillDisplay,
    };
    use wire::skill_progress::{SkillProgress, SkillProgressSnapshot};

    // ActorVitalsV1: empty, full/Serene, then one refunded charge after spending
    // with Serene broken. Status replies: active flag, little-endian melee/shielding.
    const EMPTY: &[u8] = &[8, 100, 16, 100, 24, 100, 32, 100];
    const FILLED: &[u8] = &[8, 100, 16, 100, 24, 90, 32, 100, 48, 5, 56, 1];
    const SPENT: &[u8] = &[8, 100, 16, 100, 24, 70, 32, 100, 48, 1];
    const ACTIVE: &[u8] = &[1, 1, 0, 0, 0, 6, 0, 0, 0];
    const EXPIRED: &[u8] = &[0; 9];

    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let session = admit(
        client,
        &mut peer,
        &[
            CAPABILITY_BATTLE_INSTINCT_STATUS_V1,
            CAPABILITY_SKILL_DISPLAY_V1,
        ],
        wire::DomainSnapshot {
            domain_id: vitals::STATE_DOMAIN_ACTOR_VITALS,
            revision: 1,
            snapshot_type: vitals::SNAPSHOT_TYPE_ACTOR_VITALS_V1,
            payload: EMPTY,
        },
    )
    .await?;
    let mut view = PlayView::from_join(session.join_snapshot())?;
    let mut prefs = view.preferences().clone();
    prefs.show_harmony = true;
    prefs.show_serene = true;
    prefs.compact_status = false;
    view.set_preferences(prefs)?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session, commands, outbox));
    tokio::time::timeout(Duration::from_secs(5), async {
        while !link.battle_instinct_status_panel().selected
            || !link.skill_progress_panel().complete_selected
        {
            tokio::task::yield_now().await;
        }
        for (revision, actor_vitals, reply, harmony, serene, bonus, melee, shielding) in [
            (
                2,
                FILLED,
                ACTIVE,
                "Harmony: 5/5",
                "Serene: active",
                "Battle Instinct: active (+1 melee, +6 shielding)",
                31,
                36,
            ),
            (
                3,
                SPENT,
                EXPIRED,
                "Harmony: 1/5",
                "Serene: inactive",
                "Battle Instinct: inactive (+0 melee, +0 shielding)",
                30,
                30,
            ),
        ] {
            let sequence = (revision - 2) * 3 + 2;
            link.battle_instinct_status_request();
            let frame = read_frame(&mut peer).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            let request = envelope.client_command(1)?;
            assert_eq!(
                request.command_type,
                COMMAND_TYPE_BATTLE_INSTINCT_STATUS_QUERY
            );
            assert_eq!(request.command_id, (revision - 2) * 2 + 1);
            assert!(request.payload.is_empty());
            write_frame(
                &mut peer,
                &wire::encode_state_delta(
                    1,
                    sequence,
                    vitals::STATE_DOMAIN_ACTOR_VITALS,
                    revision - 1,
                    revision,
                    vitals::DELTA_TYPE_ACTOR_VITALS_V1,
                    actor_vitals,
                )?,
            )
            .await?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence + 1,
                    request.command_id,
                    wire::CommandStatus::Accepted,
                    reply,
                )?,
            )
            .await?;
            let expected = BattleInstinctStatus::decode(reply).ok_or("recorded status")?;
            while link.battle_instinct_status_panel().snapshot != Some(expected) {
                tokio::task::yield_now().await;
            }
            link.skill_progress_request();
            let frame = read_frame(&mut peer).await?;
            let envelope = wire::decode_wire_envelope(&frame)?;
            let request = envelope.client_command(1)?;
            assert_eq!(request.command_type, COMMAND_TYPE_SKILL_DISPLAY_QUERY);
            assert_eq!(request.command_id, (revision - 2) * 2 + 2);
            assert!(request.payload.is_empty());
            let skills = SkillDisplay {
                trained: SkillProgressSnapshot {
                    skills: [SkillProgress {
                        level: 30,
                        progress: 0,
                        required: 100,
                        percent: 0,
                    }; 8],
                },
                level: 500,
                loyalty_levels: [30; 8],
                current_levels: Some([30, 30, melee, melee, melee, 30, shielding, 30]),
                ..Default::default()
            };
            let skill_reply = skills.encode().ok_or("skill display payload")?;
            write_frame(
                &mut peer,
                &wire::encode_command_result(
                    1,
                    sequence + 2,
                    request.command_id,
                    wire::CommandStatus::Accepted,
                    &skill_reply,
                )?,
            )
            .await?;
            while link.skill_progress_panel().pending {
                tokio::task::yield_now().await;
            }
            let panel = link.skill_progress_panel();
            assert_eq!(panel.complete, Some(skills));
            let text = oteryn_client_ui::skill_progress::panel_text(&panel);
            assert!(
                text.contains(&format!("Sword: 30 / 30 / {melee}")),
                "{text}"
            );
            assert!(
                text.contains(&format!("Shielding: 30 / 30 / {shielding}")),
                "{text}"
            );

            view.tick(&link).map_err(|error| format!("{error:?}"))?;
            let rendered = view.hud_status();
            for label in [harmony, serene, bonus] {
                assert_eq!(rendered.matches(label).count(), 1, "{rendered}");
            }
        }
        Ok::<(), Error>(())
    })
    .await??;
    drop(link);
    tokio::time::timeout(Duration::from_secs(5), task).await??;
    Ok(())
}
