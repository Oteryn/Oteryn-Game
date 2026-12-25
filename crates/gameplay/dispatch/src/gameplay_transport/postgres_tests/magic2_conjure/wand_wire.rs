//! Committed conjure effects are published once, even when a command replays.
use super::{NonZeroU32, SpellCastDisposition, SpellCastIntent, TestResult, cooldown_wire, debug};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;

pub(super) async fn assert_wand_on_wire(
    owner: &crate::gameplay_transport::ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: crate::gameplay_transport::connection::AdmittedSession,
    intent: SpellCastIntent,
    wand: NonZeroU32,
    check_cooldowns: bool,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::{ConnectionEnd, IDLE_LIVENESS, serve_admitted};
    use crate::gameplay_transport::tcp_tls::{read_frame, write_frame};
    use oteryn_protocol_oteryn::{
        ClientCommandValue, CommandStatus, MessageType, actor_spell, decode_command_result,
        decode_state_delta, decode_wire_envelope, encode_client_command, item_view,
        world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    };
    use tokio::io::AsyncWriteExt;

    let mut requested = vec![
        item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ];
    if check_cooldowns {
        requested.push(cooldown_wire::CAPABILITY_PRESENTATION_V1);
    }
    // This fixture starts at the admitted connection boundary. Its canary map
    // uses the legacy floor frame, so install the production presentation offer
    // explicitly when exercising the independently negotiated cooldown domain.
    let offered = crate::gameplay_transport::native_cue_offer::offered(
        owner.offered_capabilities(),
        check_cooldowns,
    );
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(&offered, &requested).ok_or("capability selection")?;
    let actor = admitted.runtime_actor.ok_or("caster")?;
    let _clock_guard = owner.freeze_owner_clock_for_test();
    let cast_time_us = owner.owner_now().get();
    let before = owner
        .observe_vitals(actor, admitted.game_session_id)
        .await
        .ok_or("vitals")?
        .1;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let serving = async {
        let end = serve_admitted(&mut server, admitted, owner, IDLE_LIVENESS).await;
        drop(server);
        end
    };
    let driving = async {
        let initial = read_join_cooldowns(&mut client).await?;
        assert_eq!(initial.is_some(), check_cooldowns);
        assert!(initial.is_none_or(|value| value.entries.is_empty()));
        let command_id = admitted.continuity.next_command_id;
        let payload = actor_spell::encode_spell_cast_intent(&intent);
        let cast_command = |command_id| {
            encode_client_command(
                admitted.continuity.connection_generation,
                &ClientCommandValue {
                    command_id,
                    command_type: actor_spell::COMMAND_TYPE_WORLD_ACTOR_SPELL_CAST_INTENT,
                    payload: &payload,
                },
            )
            .map_err(debug)
        };
        let command = cast_command(command_id)?;
        write_frame(&mut client, &command).await?;
        let mut results = 0;
        let mut inventories = Vec::new();
        let mut mana = Vec::new();
        let mut cooldowns = Vec::new();
        loop {
            let frame = read_frame(&mut client).await?;
            let envelope = decode_wire_envelope(&frame).map_err(debug)?;
            match envelope.message_type() {
                MessageType::CommandResult => {
                    let result = decode_command_result(envelope.payload()).map_err(debug)?;
                    if results == 2 {
                        assert_eq!(result.command_id, command_id + 1);
                        assert_eq!(result.status, CommandStatus::Accepted);
                        assert_eq!(
                            actor_spell::decode_spell_cast_result(result.payload).map_err(debug)?,
                            SpellCastDisposition::CoolingDown
                        );
                        break;
                    }
                    assert_eq!(result.command_id, command_id);
                    assert_eq!(
                        result.status,
                        if results == 0 {
                            CommandStatus::Accepted
                        } else {
                            CommandStatus::DuplicateReplay
                        },
                    );
                    assert_eq!(
                        actor_spell::decode_spell_cast_result(result.payload).map_err(debug)?,
                        SpellCastDisposition::Cast
                    );
                    results += 1;
                    if results == 1 {
                        write_frame(&mut client, &command).await?;
                    } else if check_cooldowns {
                        write_frame(&mut client, &cast_command(command_id + 1)?).await?;
                    } else {
                        break;
                    }
                }
                MessageType::StateDelta => {
                    let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                    match delta.domain_id {
                        cooldown_wire::STATE_DOMAIN_ACTOR_COOLDOWNS => {
                            assert_eq!((delta.base_revision, delta.new_revision), (0, 1));
                            assert_eq!(
                                delta.delta_type,
                                cooldown_wire::DELTA_TYPE_ACTOR_COOLDOWNS_V1
                            );
                            cooldowns.push(
                                cooldown_wire::decode_actor_cooldowns(delta.payload)
                                    .map_err(debug)?,
                            );
                        }
                        item_view::STATE_DOMAIN_CHARACTER_INVENTORY => {
                            inventories.push(
                                item_view::decode_character_inventory(delta.payload)
                                    .map_err(debug)?,
                            );
                        }
                        actor_spell::STATE_DOMAIN_ACTOR_VITALS => {
                            mana.push(
                                actor_spell::decode_actor_vitals(delta.payload)
                                    .map_err(debug)?
                                    .mana,
                            );
                        }
                        _ => (),
                    }
                }
                _ => (),
            }
        }
        client.shutdown().await?;
        if check_cooldowns {
            use cooldown_wire::{ActorCooldown, ActorCooldownKind};
            let [cue] = cooldowns.as_slice() else {
                return Err(
                    "expected one committed cooldown delta and none on duplicate replay".into(),
                );
            };
            assert_eq!(cue.server_now_ms, cast_time_us / 1_000);
            // Wire timestamps round the current time down and deadlines up.
            assert_eq!(
                cue.entries,
                [
                    ActorCooldown {
                        kind: ActorCooldownKind::Spell,
                        id: intent.spell.get(),
                        expires_at_ms: (cast_time_us + 1_800_000_000).div_ceil(1_000),
                    },
                    ActorCooldown {
                        kind: ActorCooldownKind::Group,
                        id: 3, // S9 Support group.
                        expires_at_ms: (cast_time_us + 2_000_000).div_ceil(1_000),
                    },
                ]
            );
        } else {
            assert!(
                cooldowns.is_empty(),
                "presentation capability was not selected"
            );
        }
        assert_eq!(mana, [before.mana - 250], "one debit of exactly 250 mana");
        assert_eq!(
            inventories.len(),
            1,
            "the committed spell must publish one inventory delta"
        );
        let [inventory] = inventories.as_slice() else {
            return Err("expected one inventory delta".into());
        };
        assert_eq!(
            inventory
                .entries
                .iter()
                .filter(|item| item.item_definition_ref == wand)
                .map(|item| item.count.get())
                .sum::<u32>(),
            1,
            "one Wand of Darkness in the caster's published backpack"
        );
        Ok::<_, Box<dyn std::error::Error>>(())
    };
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(45), async {
        tokio::join!(serving, driving)
    })
    .await?;
    result?;
    assert!(
        matches!(end, ConnectionEnd::AdmittedThenDisconnected(_)),
        "{end:?}"
    );
    Ok(())
}

async fn read_join_cooldowns(
    client: &mut tokio::io::DuplexStream,
) -> TestResult<Option<cooldown_wire::ActorCooldowns>> {
    use crate::gameplay_transport::tcp_tls::read_frame;
    use oteryn_protocol_oteryn::{
        MessageType, decode_snapshot_body, decode_snapshot_chunk_framing, decode_wire_envelope,
    };

    let mut body = Vec::new();
    loop {
        let frame = read_frame(client).await?;
        let envelope = decode_wire_envelope(&frame).map_err(debug)?;
        match envelope.message_type() {
            MessageType::SnapshotChunk => {
                let (_, bytes) =
                    decode_snapshot_chunk_framing(envelope.payload()).map_err(debug)?;
                body.extend_from_slice(bytes);
            }
            MessageType::SnapshotCommit => break,
            _ => (),
        }
    }
    let domains = decode_snapshot_body(&body).map_err(debug)?;
    let Some(domain) = domains
        .iter()
        .find(|domain| domain.domain_id == cooldown_wire::STATE_DOMAIN_ACTOR_COOLDOWNS)
    else {
        return Ok(None);
    };
    assert_eq!(domain.revision, 0);
    assert_eq!(
        domain.snapshot_type,
        cooldown_wire::SNAPSHOT_TYPE_ACTOR_COOLDOWNS_V1
    );
    Ok(Some(
        cooldown_wire::decode_actor_cooldowns(domain.payload).map_err(debug)?,
    ))
}
