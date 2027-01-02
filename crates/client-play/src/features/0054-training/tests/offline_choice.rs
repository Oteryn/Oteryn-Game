use super::{Error, PlayLink, play_channel, ready, run_session};
use crate::play::FeatureForm;
use oteryn_session::test_support::wire::{self, DomainSnapshot, loop_training};
use oteryn_session::{Admission, Session, read_frame, write_frame};
use std::time::Duration;
use tokio::io::DuplexStream;

fn id(marker: u8) -> [u8; 16] {
    let mut bytes = [marker; 16];
    bytes[6] = 0x70;
    bytes[8] = 0x80;
    bytes
}

async fn admit_peer(peer: &mut DuplexStream, caps: &[u32]) -> Result<(), Error> {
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
    let origin = wire::world_spatial::ActorPosition {
        x: 100,
        y: 100,
        floor: 7,
    };
    let content_generation = [17; 32];
    let own_identity = id(5);
    let spatial = wire::world_spatial_entities::encode_world_spatial_entities_snapshot(
        &wire::world_spatial_entities::WorldSpatialEntitiesSnapshot {
            content_generation,
            actor_position: origin,
            own_identity,
            entities: vec![wire::world_spatial_entities::WorldSpatialEntity {
                kind: wire::world_spatial_entities::EntityKind::Player,
                entity: wire::world_spatial_entities::EntityRef {
                    identity: own_identity,
                    generation: 1,
                },
                position: origin,
                detail: wire::world_spatial_entities::EntityDetail::Actor {
                    direction: wire::world_spatial::StepDirection::South,
                    appearance_ref: 1,
                    health_percent: 100,
                },
                motion: None,
                display_name: None,
            }],
        },
    )
    .map_err(|e| format!("{e:?}"))?;
    let inventory = wire::item_view::encode_character_inventory(&Default::default())
        .map_err(|e| format!("{e:?}"))?;
    let map = wire::world_map::encode_world_map_snapshot(&wire::world_map::WorldMapViewSnapshot {
        header: wire::world_map::MapViewHeader {
            content_generation,
            bundle_digest: [18; 32],
            reset_epoch: 1,
            origin,
            first_visible_floor: wire::world_map::first_visible_floor_start(origin.floor),
        },
        tiles: vec![],
    })
    .map_err(|e| format!("{e:?}"))?;
    for frame in wire::encode_single_chunk_snapshot(
        1,
        1,
        0,
        &[
            DomainSnapshot {
                domain_id: 1,
                revision: 1,
                snapshot_type: 2,
                payload: &spatial,
            },
            DomainSnapshot {
                domain_id: 9,
                revision: 1,
                snapshot_type: 1,
                payload: &inventory,
            },
            DomainSnapshot {
                domain_id: 17,
                revision: 1,
                snapshot_type: 1,
                payload: &map,
            },
        ],
    )? {
        write_frame(peer, &frame).await?;
    }
    Ok(())
}

async fn exchange(
    peer: &mut DuplexStream,
    kind: u32,
    payload: &[u8],
    status: wire::CommandStatus,
    reply: &[u8],
) -> Result<(), Error> {
    let frame = read_frame(peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!((command.command_type, command.payload), (kind, payload));
    write_frame(
        peer,
        &wire::encode_command_result(1, command.command_id, command.command_id, status, reply)?,
    )
    .await?;
    Ok(())
}

fn click(link: &PlayLink, form: FeatureForm, caption: &str) -> Result<(), Error> {
    let view = link.feature_form_view(form);
    let action = view
        .buttons
        .iter()
        .position(|label| *label == caption)
        .ok_or_else(|| format!("missing training action {caption}"))?;
    link.feature_form_submit(form, action, view.fields);
    assert!(link.training_panel().pending);
    Ok(())
}

async fn play(choice: bool) -> Result<(), Error> {
    let mut caps = vec![4, 6, 18, 21, 54];
    if choice {
        caps.push(604);
    }
    let (client, mut peer) = tokio::io::duplex(64 * 1024);
    let (session, joined) = tokio::join!(
        Session::admit(
            client,
            Admission {
                appearance_items: None,
                schema_revision: 1,
                character_id: wire::CharacterId::decode(&id(4))?,
                admission_material: b"training",
                client_build_id: "training-choice-test",
                supported_capabilities: &caps,
                deadline: Duration::from_secs(3),
            }
        ),
        admit_peer(&mut peer, &caps),
    );
    joined?;
    let (link, commands, outbox) = play_channel();
    let completion = link.training_completion();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    ready(&link).await?;
    link.training_open();
    let form = FeatureForm::all()
        .iter()
        .copied()
        .find(|form| form.title(&link) == "Training")
        .ok_or("training form")?;
    let confirmed = loop_training::encode_training_result(loop_training::TrainingResult {
        disposition: 3,
        revision: 2,
        pool_seconds: 5400,
        charges: 0,
    })
    .map_err(|e| format!("{e:?}"))?;
    use wire::CommandStatus::{Accepted, Rejected};
    if choice {
        assert!(
            !link
                .feature_form_view(form)
                .buttons
                .contains(&"Train Sword")
        );
        // Exercise the invalid-reply form presentation independently of the
        // transport, which now poisons on malformed accepted skill comparisons.
        let (invalid_link, mut invalid_commands, invalid_outbox) = play_channel();
        crate::play::mailbox::lock(&invalid_outbox.0)
            .properties
            .training = link.training_panel();
        click(&invalid_link, form, "Compare skills")?;
        let command = invalid_outbox
            .fixture_feature_command(invalid_commands.try_recv()?)
            .ok_or("invalid comparison fixture command")?;
        assert_eq!((command.kind, command.payload.as_slice()), (6369, &[][..]));
        assert!(invalid_outbox.settle_fixture_feature(
            |pending| pending == &command,
            &oteryn_session::GatedCommandResult {
                command_id: 1,
                server_sequence: 1,
                status: Accepted,
                payload: vec![1],
            },
        ));
        assert!(
            invalid_link
                .feature_form_view(form)
                .text
                .contains("Invalid training reply")
        );
        assert!(
            !invalid_link
                .feature_form_view(form)
                .buttons
                .contains(&"Train Sword")
        );

        click(&link, form, "Compare skills")?;
        let comparison = loop_training::OfflineTrainingSkills {
            levels: [20, 10, 30, 40, 50, 60],
            pool_minutes: 90,
        };
        exchange(&mut peer, 6369, &[], Accepted, &comparison.encode()).await?;
        ready(&link).await?;
        let view = link.feature_form_view(form);
        for text in [
            "Magic: 20",
            "Fist: 10",
            "Club: 30",
            "Sword: 40",
            "Axe: 50",
            "Distance: 60",
            "Offline training: 90 minutes",
        ] {
            assert!(view.text.contains(text), "missing {text} in {}", view.text);
        }
        assert!(!completion());

        click(&link, form, "Train Sword")?;
        let refused = loop_training::encode_training_result(loop_training::TrainingResult::REFUSED)
            .map_err(|e| format!("{e:?}"))?;
        exchange(&mut peer, 6370, &[3], Rejected, &refused).await?;
        ready(&link).await?;
        assert!(!completion());
        assert!(link.feature_form_view(form).text.contains("refused"));

        click(&link, form, "Train Sword")?;
        exchange(&mut peer, 6370, &[3], Accepted, &confirmed).await?;
        task.await?;
        assert!(completion());
        #[cfg(bevy_shell)]
        {
            assert!(
                link.take_window_notices()
                    .iter()
                    .any(|notice| notice.text.contains("Offline training selected"))
            );
            let status = crate::play::test_window::offline_training_logout_status(link)?;
            assert!(status.contains("Offline training confirmed"), "{status}");
        }
    } else {
        assert_eq!(
            link.feature_form_view(form).buttons,
            ["Offline", "Start", "Status", "Stop"]
        );
        link.training_edit(0, "4242".into());
        click(&link, form, "Offline")?;
        exchange(&mut peer, 66, &[8, 0x92, 0x21], Accepted, &confirmed).await?;
        task.await?;
        assert!(completion());
    }
    Ok(())
}

fn scenario(choice: bool) -> Result<(), Error> {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()?
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), play(choice)).await?
                })
        })?
        .join()
        .map_err(|_| "training choice scenario thread failed")?
}

#[cfg_attr(not(bevy_shell), test)]
pub fn gap_0604_offline_training_skill_choice() -> Result<(), Error> {
    scenario(true)
}

#[cfg_attr(not(bevy_shell), test)]
pub fn gap_0604_training_without_choice_keeps_old_statue_bytes() -> Result<(), Error> {
    scenario(false)
}
