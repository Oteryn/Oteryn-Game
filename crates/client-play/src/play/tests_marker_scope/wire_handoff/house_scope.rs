use super::{
    DomainSnapshot, DuplexStream, Error, admit, id, join, lock, play_channel, read_frame,
    run_session, scenario, snapshot, spatial, wire, write_frame,
};

const HOUSE_KEY: &str = "oteryn:content.house.test";

type HouseTransfer = (
    crate::play::PlayLink,
    DuplexStream,
    tokio::task::JoinHandle<()>,
);

pub(super) fn quick_loot_domain(payload: &[u8]) -> DomainSnapshot<'_> {
    use oteryn_session::quick_loot::{
        SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1, STATE_DOMAIN_QUICK_LOOT,
    };
    DomainSnapshot {
        domain_id: STATE_DOMAIN_QUICK_LOOT,
        revision: 1,
        snapshot_type: SNAPSHOT_TYPE_QUICK_LOOT_FILTERS_V1,
        payload,
    }
}

async fn start_house_transfer(
    source_message: bool,
    inspect_publication: bool,
    ambient: bool,
    quick_loot: Option<&[u8]>,
    capabilities: &[u32],
) -> Result<HouseTransfer, Error> {
    use oteryn_session::property_services::house_transfer as house;
    use wire::{presentation, zones_nologout as messages};
    let mut caps = vec![86];
    caps.extend_from_slice(capabilities);
    if source_message {
        caps.push(messages::CAPABILITY_ZONES_NOLOGOUT_V1);
    }
    if ambient {
        caps.extend([
            wire::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            presentation::CAPABILITY_AMBIENT_SOUND_V1,
        ]);
    }
    if quick_loot.is_some() {
        use oteryn_session::quick_loot::{
            CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1, CAPABILITY_QUICK_LOOT_V1,
        };
        caps.extend([
            CAPABILITY_QUICK_LOOT_V1,
            CAPABILITY_QUICK_LOOT_FILTER_SNAPSHOT_V1,
        ]);
    }
    caps.sort_unstable();
    let (client, mut peer) = tokio::io::duplex(256 * 1024);
    let (session, joined) = tokio::join!(admit(client, &caps), join(&mut peer, &caps));
    joined?;
    let (link, commands, outbox) = play_channel();
    let task = tokio::spawn(run_session(session?, commands, outbox));
    while !link.house_transfer_panel().selected {
        tokio::task::yield_now().await;
    }
    link.house_transfer_edit(0, HOUSE_KEY.into());
    link.house_transfer_request(oteryn_client_ui::house_transfer::Intent::Enter);
    let frame = read_frame(&mut peer).await?;
    let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
    assert_eq!(command.command_type, house::COMMAND_TYPE_HOUSE_TRANSFER);
    if inspect_publication {
        let shared = link.mailbox.clone();
        crate::play::activity_scope::BEFORE_SCOPE_MARKER.with(|hook| {
            hook.replace(Some(Box::new(move || {
                if let Ok(state) = shared.try_lock() {
                    assert!(
                        state.pushed.own.is_none() || state.pushed.scope_session == Some(id(5)),
                        "observer saw the destination snapshot without its presentation marker"
                    );
                }
            })));
        });
    }
    if source_message {
        let payload = messages::encode_server_message(&messages::ServerMessage::Warning(
            "source raid".into(),
        ))
        .map_err(|error| format!("{error:?}"))?;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(1, 1, 57, 1, 2, 1, &payload)?,
        )
        .await?;
    }
    let ack = house::encode_house_transfer_ack(&house::HouseTransferAck {
        transfer: id(9),
        session: id(5),
        world: id(2),
        channel: id(3),
        house: Some(HOUSE_KEY.into()),
        scope_generation: 2,
        connection_generation: 1,
        lease_generation: 2,
        selection: caps,
        position: [200, 0, 0],
    })
    .map_err(|error| format!("{error:?}"))?;
    let result_sequence = if source_message { 2 } else { 1 };
    write_frame(
        &mut peer,
        &wire::encode_command_result(
            1,
            result_sequence,
            command.command_id,
            wire::CommandStatus::Accepted,
            &ack,
        )?,
    )
    .await?;
    let spatial = spatial(200);
    let mut domains = vec![DomainSnapshot {
        domain_id: house::STATE_DOMAIN_HOUSE_SCOPE,
        revision: 1,
        snapshot_type: 1,
        payload: &ack,
    }];
    if !ambient {
        domains.push(DomainSnapshot {
            domain_id: 1,
            revision: 1,
            snapshot_type: 1,
            payload: &spatial,
        });
    }
    let motd = messages::encode_server_message(&messages::ServerMessage::StatusText(
        "destination welcome".into(),
    ))
    .map_err(|error| format!("{error:?}"))?;
    if source_message {
        domains.push(DomainSnapshot {
            domain_id: 57,
            revision: 1,
            snapshot_type: 1,
            payload: &motd,
        });
    }
    if let Some(payload) = quick_loot {
        domains.push(quick_loot_domain(payload));
    }
    let snapshot_sequence = if ambient {
        let payload = presentation::encode_presentation_batch(&[presentation::PresentationEvent {
            decision_ordinal: 1,
            emission_ordinal: 1,
            kind: presentation::PresentationEventKind::AmbientSound { cue_id: 0 },
        }])
        .map_err(|error| format!("{error:?}"))?;
        let stop_sequence = result_sequence + 1;
        write_frame(
            &mut peer,
            &wire::encode_state_delta(
                1,
                stop_sequence,
                presentation::STATE_DOMAIN_AMBIENT_SOUND,
                0,
                1,
                1,
                &payload,
            )?,
        )
        .await?;
        stop_sequence + 1
    } else {
        1
    };
    snapshot(&mut peer, snapshot_sequence, &domains).await?;
    Ok((link, peer, task))
}

async fn enter_house(
    source_message: bool,
    inspect_publication: bool,
    ambient: bool,
) -> Result<HouseTransfer, Error> {
    enter_house_with(source_message, inspect_publication, ambient, &[]).await
}

async fn enter_house_with(
    source_message: bool,
    inspect_publication: bool,
    ambient: bool,
    capabilities: &[u32],
) -> Result<HouseTransfer, Error> {
    let (link, peer, task) = start_house_transfer(
        source_message,
        inspect_publication,
        ambient,
        None,
        capabilities,
    )
    .await?;
    while lock(&link.mailbox).pushed.scope_session != Some(id(5)) && !task.is_finished() {
        tokio::task::yield_now().await;
    }
    assert_eq!(lock(&link.mailbox).pushed.scope_session, Some(id(5)));
    if inspect_publication {
        crate::play::activity_scope::BEFORE_SCOPE_MARKER
            .with(|hook| assert!(hook.borrow().is_none()));
    }
    Ok((link, peer, task))
}

#[test]
fn house_snapshot_and_presentation_marker_are_published_together() -> Result<(), Error> {
    scenario(async {
        let (link, _peer, task) = enter_house(false, true, false).await?;
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn house_transfer_drops_inflight_source_events_and_keeps_destination_motd() -> Result<(), Error> {
    scenario(async {
        let (link, _peer, task) = enter_house(true, false, false).await?;
        let mut view = super::super::view()?;
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        let messages: Vec<_> = view
            .server_messages()
            .map(|message| &message.value)
            .collect();
        assert_eq!(
            messages,
            [&wire::zones_nologout::ServerMessage::StatusText(
                "destination welcome".into()
            )],
            "source event queued before the House ACK leaked into the destination"
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn house_transfer_receipt_and_exit_key_survive_destination_initialization() -> Result<(), Error> {
    use oteryn_session::property_services::house_transfer as house;
    scenario(async {
        let (link, mut peer, task) = enter_house(false, false, false).await?;
        let mut view = super::super::view()?;
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        while !link.house_transfer_panel().selected {
            tokio::task::yield_now().await;
        }
        link.house_transfer_open();
        let panel = link.house_transfer_panel();
        assert!(
            panel.summary.contains(HOUSE_KEY) && !panel.feedback.is_empty(),
            "destination initialization erased the committed House receipt"
        );
        link.house_transfer_request(oteryn_client_ui::house_transfer::Intent::Exit);
        let frame = read_frame(&mut peer).await?;
        let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
        let intent = house::decode_house_transfer_intent(command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert!(intent.exit);
        assert_eq!(intent.house, HOUSE_KEY);
        drop(peer);
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn house_transfer_publishes_wire_ambient_stop_with_destination() -> Result<(), Error> {
    scenario(async {
        let (link, _peer, task) = enter_house(false, false, true).await?;
        assert_eq!(
            lock(&link.mailbox).pushed.sounds,
            [crate::play::SoundCue {
                id: 0,
                source: wire::presentation::PresentationSource::Global,
                ambient: true,
                place: crate::play::SoundPlace::Here,
            }]
        );
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn s6nsb_named_move_out_in_house_reaches_routed_query_and_cancel() -> Result<(), Error> {
    use oteryn_protocol_oteryn::house_move_out as move_out;
    scenario(async {
        for detail in [true, false] {
            let mut caps = vec![
                wire::house::CAPABILITY_HOUSE_V1,
                move_out::CAPABILITY_HOUSE_MOVE_OUT_V1,
            ];
            if detail {
                caps.extend([66, 744]);
            }
            let (link, mut peer, task) = enter_house_with(false, false, false, &caps).await?;
            let mut play_view = super::super::view()?;
            play_view
                .tick(&link)
                .map_err(|error| format!("{error:?}"))?;
            while !link.house_move_out_panel().selected && !task.is_finished() {
                tokio::task::yield_now().await;
            }
            link.house_move_out_open();
            let form = super::server_details::form(&link, "House move-out")?;
            let view = link.feature_form_view(form);
            assert!(view.open, "named move-out must be reachable inside a house");
            assert_eq!(view.fields[0], HOUSE_KEY);
            for (button, kind, action, state) in [(0, 77, 0, 1), (2, 76, 2, 4)] {
                link.feature_form_submit(form, button, vec![HOUSE_KEY.into()]);
                let frame = read_frame(&mut peer).await?;
                let command = wire::decode_wire_envelope(&frame)?.client_command(1)?;
                assert_eq!(command.command_type, kind);
                assert_eq!(
                    move_out::decode_house_move_out_request(command.payload)
                        .map_err(|e| format!("{e:?}"))?,
                    move_out::HouseMoveOutRequest {
                        house: HOUSE_KEY.into(),
                        action,
                        due_at_unix_ms: 0
                    }
                );
                let payload = move_out::encode_house_move_out_reply(&move_out::HouseMoveOutReply {
                    operation: Some(id(8)),
                    state,
                    due_at_unix_ms: 1_800_000_000_000,
                    census_count: 0,
                    delivered: 0,
                })
                .map_err(|e| format!("{e:?}"))?;
                write_frame(
                    &mut peer,
                    &wire::encode_command_result(
                        1,
                        command.command_id + 1,
                        command.command_id,
                        wire::CommandStatus::Accepted,
                        &payload,
                    )?,
                )
                .await?;
                while link.house_move_out_panel().pending {
                    tokio::task::yield_now().await;
                }
                let text = link.feature_form_view(form).text;
                let expected = if action == 0 {
                    "Notice: due"
                } else {
                    "Cancelled: due"
                };
                assert!(text.contains(expected), "{text}");
            }
            drop(link);
            task.await?;
        }
        Ok(())
    })
}

#[test]
fn house_handoff_restores_destination_quick_loot_filters() -> Result<(), Error> {
    use oteryn_session::quick_loot::{
        QuickLootFilterMode, QuickLootFilterSnapshot, encode_quick_loot_filter_snapshot,
    };
    scenario(async {
        let expected = QuickLootFilterSnapshot {
            active_mode: QuickLootFilterMode::Accept,
            skipped_definition_refs: [25].into(),
            accepted_definition_refs: [31, 37].into(),
        };
        let payload =
            encode_quick_loot_filter_snapshot(&expected).map_err(|error| format!("{error:?}"))?;
        let (link, _peer, task) =
            start_house_transfer(false, false, false, Some(&payload), &[]).await?;
        while lock(&link.mailbox).pushed.scope_session != Some(id(5)) && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        assert_eq!(lock(&link.mailbox).pushed.scope_session, Some(id(5)));
        let mut view = super::super::view()?;
        view.tick(&link).map_err(|error| format!("{error:?}"))?;
        while !link.house_transfer_panel().selected && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let panel = link.quick_loot_panel();
        assert_eq!(panel.active_filter_mode, Some(expected.active_mode));
        assert_eq!(panel.skipped, expected.skipped_definition_refs);
        assert_eq!(panel.accepted, expected.accepted_definition_refs);
        drop(link);
        task.await?;
        Ok(())
    })
}

#[test]
fn house_handoff_rejects_malformed_quick_loot_mode_before_publishing() -> Result<(), Error> {
    scenario(async {
        let (link, _peer, task) =
            start_house_transfer(false, false, false, Some(&[8, 3]), &[]).await?;
        while lock(&link.mailbox).pushed.scope_session != Some(id(5)) && !task.is_finished() {
            tokio::task::yield_now().await;
        }
        assert_ne!(lock(&link.mailbox).pushed.scope_session, Some(id(5)));
        assert!(task.is_finished());
        task.await?;
        Ok(())
    })
}
