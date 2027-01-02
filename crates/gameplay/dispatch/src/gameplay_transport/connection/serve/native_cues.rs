//! Existing map callback receipts delivered on the native connection cadence.
use super::*;

/// Presentation observation is independently negotiated from casting. Preserve
/// any existing producer's rows and cooldown data; fill only absent domains.
pub(super) fn observation_snapshots(
    selected: &crate::gameplay_transport::capabilities::SelectedCapabilities,
    presentation_revision: u64,
    domains: &mut Vec<crate::gameplay_transport::item_view::ItemViewSnapshotDomain>,
) -> Result<(), ServeEnd> {
    use crate::gameplay_transport::item_view::ItemViewSnapshotDomain as Domain;
    use oteryn_protocol_oteryn::presentation as wire;
    if !selected.contains(wire::CAPABILITY_PRESENTATION_V1) {
        return Ok(());
    }
    if !domains
        .iter()
        .any(|row| row.domain_id == wire::STATE_DOMAIN_WORLD_PRESENTATION)
    {
        domains.push(Domain {
            domain_id: wire::STATE_DOMAIN_WORLD_PRESENTATION,
            revision: presentation_revision,
            snapshot_type: wire::SNAPSHOT_TYPE_WORLD_PRESENTATION_V1,
            payload: wire::encode_presentation_snapshot(),
        });
    }
    if !domains
        .iter()
        .any(|row| row.domain_id == wire::STATE_DOMAIN_ACTOR_COOLDOWNS)
    {
        domains.push(Domain {
            domain_id: wire::STATE_DOMAIN_ACTOR_COOLDOWNS,
            revision: 0,
            snapshot_type: wire::SNAPSHOT_TYPE_ACTOR_COOLDOWNS_V1,
            payload: wire::encode_actor_cooldowns(&wire::ActorCooldowns {
                // Empty observation has no deadlines or clock debt. A real
                // cooldown producer retains its own complete clocked row.
                server_now_ms: 0,
                rtt_ms: None,
                entries: Vec::new(),
            })
            .map_err(|error| {
                command::disconnected(
                    "native_cues.observation_snapshots.encode_snapshot",
                    format_args!("{error:?}"),
                )
            })?,
        });
    }
    Ok(())
}

pub(super) async fn snapshot_observations<A: FreshAdmissionAuthority>(
    authority: &A,
    actor: ExactActorRef,
    admitted: &AdmittedSession,
    domains: &mut Vec<crate::gameplay_transport::item_view::ItemViewSnapshotDomain>,
) -> Result<(), ServeEnd> {
    observation_snapshots(
        &admitted.continuity.selected_capabilities,
        admitted.continuity.presentation_revision,
        domains,
    )?;
    if admitted
        .continuity
        .selected_capabilities
        .contains(oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1)
    {
        let native = authority
            .native_current_actor_map_cue_frame(actor, admitted.game_session_id)
            .await
            .ok_or_else(|| {
                command::disconnected("native_cues.snapshot_observations.map_cues", "none")
            })?;
        let row = domains
            .iter_mut()
            .find(|row| {
                row.domain_id
                    == oteryn_protocol_oteryn::presentation::STATE_DOMAIN_WORLD_PRESENTATION
            })
            .ok_or_else(|| {
                command::disconnected("native_cues.snapshot_observations.domain", "none")
            })?;
        if !row.payload.is_empty() || !matches!(row.snapshot_type, 1 | 2) {
            return Err(command::disconnected(
                "native_cues.snapshot_observations.domain_shape",
                "invalid",
            ));
        }
        row.snapshot_type = if native {
            oteryn_protocol_oteryn::native_map_cues::SNAPSHOT_TYPE_NATIVE_MAP_CUE_BASIS_V1
        } else {
            1
        };
    }
    Ok(())
}

/// House commands retain their own live loop, but consume the same scoped
/// movement-effect owner and negotiated presentation frame as Channel commands.
pub(super) async fn refresh_house_effects<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    actor: ExactActorRef,
    admitted: &mut AdmittedSession,
    cursor: &mut u64,
) -> Result<(), ServeEnd> {
    use oteryn_protocol_oteryn::presentation as wire;
    let selected = admitted.continuity.selected_capabilities;
    if !selected.contains(wire::CAPABILITY_PRESENTATION_V1) {
        return Ok(());
    }
    let effects = authority
        .observe_current_actor_movement_effects(actor, admitted.game_session_id, *cursor)
        .await;
    let Some(next) = effects.last().map(|entry| entry.0) else {
        return Ok(());
    };
    let Some(native) = authority
        .native_current_actor_map_cue_frame(actor, admitted.game_session_id)
        .await
    else {
        return Ok(());
    };
    let Some(channel) = authority.observe_visible_entities(actor).await else {
        return Ok(());
    };
    let Some(observer) = observer(&channel, actor) else {
        return Ok(());
    };
    let native = native
        && selected
            .contains(oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1);
    let events: Vec<_> = effects
        .into_iter()
        .filter(|(_, position, _)| super::outbound::movement_effect_visible(observer, *position))
        .enumerate()
        .filter_map(|(index, (_, position, effect))| {
            super::outbound::movement_magic_effect_event(
                u32::try_from(index + 1).ok()?,
                position,
                effect,
            )
        })
        .collect();
    if !events.is_empty() {
        if selected.contains(290) {
            authority.cast_effects(*admitted, &events).await;
        }
        let payload = if native {
            oteryn_protocol_oteryn::native_map_cues::encode_native_map_presentation_batch(&events)
        } else {
            wire::encode_presentation_batch(&events)
        }
        .map_err(|error| {
            command::disconnected(
                "native_cues.refresh_house_effects.encode_batch",
                format_args!("{error:?}"),
            )
        })?;
        let revision = admitted
            .continuity
            .presentation_revision
            .checked_add(1)
            .ok_or_else(|| {
                command::disconnected("native_cues.refresh_house_effects.revision", "none")
            })?;
        let sequence = admitted
            .continuity
            .server_sequence
            .checked_add(1)
            .ok_or_else(|| {
                command::disconnected("native_cues.refresh_house_effects.sequence", "none")
            })?;
        let frame = encode_state_delta(
            admitted.continuity.connection_generation,
            sequence,
            wire::STATE_DOMAIN_WORLD_PRESENTATION,
            admitted.continuity.presentation_revision,
            revision,
            if native {
                oteryn_protocol_oteryn::native_map_cues::DELTA_TYPE_NATIVE_MAP_PRESENTATION_V1
            } else {
                wire::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1
            },
            &payload,
        )
        .map_err(|error| {
            command::disconnected(
                "native_cues.refresh_house_effects.encode_delta",
                format_args!("{error:?}"),
            )
        })?;
        write_frame(stream, &frame).await.map_err(|error| {
            command::disconnected(
                "native_cues.refresh_house_effects.write_delta",
                format_args!("{:?}", error.kind()),
            )
        })?;
        admitted.continuity.server_sequence = sequence;
        admitted.continuity.presentation_revision = revision;
    }
    *cursor = next;
    Ok(())
}

fn observer(
    channel: &crate::gameplay_transport::world_spatial::ChannelEntities,
    actor: ExactActorRef,
) -> Option<oteryn_protocol_oteryn::world_spatial::ActorPosition> {
    channel
        .entities
        .iter()
        .find(|entry| {
            entry.identity == channel.observer
                && entry.identity == actor.placement_identity()
                && entry.generation == actor.actor_local_generation()
        })
        .map(|entry| entry.position)
}
// Map callback positions use the bundle tile index's signed floor.
fn cue_floor(floor: i8) -> Option<i16> {
    (-15..=0).contains(&floor).then_some(-i16::from(floor))
}
fn speech_line(
    speech: &crate::map::facts::MovementSpeech,
    channel: &crate::gameplay_transport::world_spatial::ChannelEntities,
    observer: oteryn_protocol_oteryn::world_spatial::ActorPosition,
    monster_mode: bool,
    monster_yells: bool,
) -> Option<ChatLine> {
    use crate::chat::{ChatPosition, Heard, SpeechMode};
    use oteryn_protocol_oteryn::chat::{ChatSpeaker, ChatSpeechMode};
    let floor = |floor: i16| u8::try_from(crate::movement::interest::tibia_floor(floor)?).ok();
    let mode = match speech.talk_type {
        36 => SpeechMode::Say,
        37 => SpeechMode::Yell,
        _ => return None,
    };
    if crate::chat::hears(
        mode,
        ChatPosition {
            x: i32::from(speech.position.x),
            y: i32::from(speech.position.y),
            floor: floor(i16::from(speech.position.floor))?,
        },
        ChatPosition {
            x: observer.x,
            y: observer.y,
            floor: floor(observer.floor)?,
        },
    ) != Some(Heard::Text)
    {
        return None;
    }
    let name = speech.captured_name.or_else(|| {
        channel
            .entities
            .iter()
            .find(|entry| {
                entry.identity == speech.speaker.placement_identity()
                    && entry.generation == speech.speaker.actor_local_generation()
            })
            .and_then(|entry| entry.display_name)
    })?;
    Some(ChatLine::Local {
        speaker: ChatSpeaker {
            identity: speech.speaker.placement_identity(),
            generation: std::num::NonZeroU64::new(speech.speaker.actor_local_generation())?,
        },
        speaker_name: name.as_str().ok()?.to_owned(),
        text: speech.text.to_owned(),
        mode: match speech.talk_type {
            37 if monster_mode && monster_yells => ChatSpeechMode::MonsterYell,
            37 => ChatSpeechMode::Yell,
            _ if monster_mode => ChatSpeechMode::MonsterSay,
            _ => ChatSpeechMode::Say,
        },
        position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
            x: i32::from(speech.position.x),
            y: i32::from(speech.position.y),
            floor: cue_floor(speech.position.floor)?,
        },
    })
}

pub(super) async fn refresh<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    use crate::map::facts::{CreatureRace, CreatureVisualKind};
    use oteryn_protocol_oteryn::presentation as wire;
    let selected = session
        .selected_capabilities
        .contains(wire::CAPABILITY_PRESENTATION_V1);
    let chat = session.chat_refresh.is_some();
    if session.native_cue_actor != session.actor {
        session.native_cue_actor = session.actor;
        session.movement_effect_revision = authority
            .observe_current_actor_movement_effects(
                session.actor,
                session.admitted.game_session_id,
                0,
            )
            .await
            .last()
            .map_or(0, |entry| entry.0);
        session.movement_speech_revision = authority
            .observe_movement_speech(0)
            .last()
            .map_or(0, |entry| entry.0);
        session.creature_visual_revision = authority
            .observe_creature_visuals(0)
            .last()
            .map_or(0, |entry| entry.0);
        return Ok(());
    }
    let mut visuals = if selected {
        authority.observe_creature_visuals(session.creature_visual_revision)
    } else {
        Vec::new()
    };
    let visual_cursor = visuals.last().map(|entry| entry.0);
    visuals.retain(|(_, kind)| match kind {
        CreatureVisualKind::MeleeDamage { target, .. } => *target == session.actor,
        // A PvP swing also shows the struck player what they received.
        CreatureVisualKind::PlayerSwingDamage {
            attacker, target, ..
        } => *attacker == session.actor || *target == session.actor,
        CreatureVisualKind::CompanionDamage { master, .. } => *master == session.actor,
        _ => true,
    });
    let effects = if selected {
        authority
            .observe_current_actor_movement_effects(
                session.actor,
                session.admitted.game_session_id,
                session.movement_effect_revision,
            )
            .await
    } else {
        Vec::new()
    };
    let speech = if chat {
        authority.observe_movement_speech(session.movement_speech_revision)
    } else {
        Vec::new()
    };
    if effects.is_empty() && visuals.is_empty() && speech.is_empty() {
        if let Some(cursor) = visual_cursor {
            session.creature_visual_revision = cursor;
        }
        return Ok(());
    }
    let Some(native_floor) = authority
        .native_current_actor_map_cue_frame(session.actor, session.admitted.game_session_id)
        .await
    else {
        return Ok(());
    };
    let native_wire = native_floor
        && session
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::native_map_cues::CAPABILITY_NATIVE_MAP_CUES_V1);
    let named = speech
        .iter()
        .any(|(_, speech)| speech.captured_name.is_none());
    let channel = if named {
        authority
            .observe_named_visible_entities(session.actor)
            .await
    } else {
        authority.observe_visible_entities(session.actor).await
    };
    let Some(channel) = channel else {
        return Ok(());
    };
    let Some(observer) = observer(&channel, session.actor) else {
        return Ok(());
    };

    let effect_cursor = effects.last().map(|entry| entry.0);
    {
        // ValueText field 7 is emitted only to a session that selected it.
        let perfect_shot_selected = session.selected_capabilities.contains(
            oteryn_protocol_oteryn::presentation::CAPABILITY_PERFECT_SHOT_PRESENTATION_V1,
        );
        let damage_text = |position: crate::map::overlay::TilePos,
                           attacker,
                           target,
                           kind,
                           value,
                           element,
                           race,
                           perfect_shot: bool| {
            if !super::outbound::movement_effect_visible(observer, position) {
                return None;
            }
            let entity_ref =
                |actor: ExactActorRef| oteryn_protocol_oteryn::world_spatial_entities::EntityRef {
                    identity: actor.placement_identity(),
                    generation: actor.actor_local_generation(),
                };
            let live_attacker = entity_ref(attacker);
            let attacker = (attacker == session.actor
                || channel.entities.iter().any(|entry| {
                    entry.identity == live_attacker.identity
                        && entry.generation == live_attacker.generation
                }))
            .then_some(live_attacker);
            Some(wire::PresentationEvent {
                decision_ordinal: 1,
                emission_ordinal: 1,
                kind: wire::PresentationEventKind::ValueText {
                    kind,
                    position: oteryn_protocol_oteryn::world_spatial::ActorPosition {
                        x: i32::from(position.x),
                        y: i32::from(position.y),
                        floor: cue_floor(position.floor)?,
                    },
                    target: entity_ref(target),
                    attacker,
                    primary: wire::PresentationValue {
                        value,
                        color:
                            crate::gameplay_transport::spell_presentation_publisher::damage_color(
                                element, race,
                            ),
                    },
                    secondary: None,
                    perfect_shot: perfect_shot && perfect_shot_selected,
                },
            })
        };
        let mut pending: Vec<_> = effects
            .into_iter()
            .map(|(seq, position, effect)| {
                (seq, CreatureVisualKind::Effect { position, effect }, false)
            })
            .collect();
        pending.extend(visuals.iter().map(|&(seq, kind)| (seq, kind, true)));
        pending.sort_by_key(|entry| entry.0);
        let events: Vec<_> = pending
            .into_iter()
            .filter_map(|(_, kind, creature)| {
                let source = if creature {
                    wire::PresentationSource::Creatures
                } else {
                    wire::PresentationSource::Own
                };
                match kind {
                    CreatureVisualKind::Effect { position, effect }
                        if super::outbound::movement_effect_visible(observer, position) =>
                    {
                        let mut event =
                            super::outbound::movement_magic_effect_event(1, position, effect)?;
                        if let wire::PresentationEventKind::MagicEffect {
                            source: event_source,
                            ..
                        } = &mut event.kind
                        {
                            *event_source = source;
                        }
                        Some(event)
                    }
                    CreatureVisualKind::Missile { from, to, missile }
                        if super::outbound::movement_effect_visible(observer, from)
                            || super::outbound::movement_effect_visible(observer, to) =>
                    {
                        let position = |p: crate::map::overlay::TilePos| {
                            Some(oteryn_protocol_oteryn::world_spatial::ActorPosition {
                                x: i32::from(p.x),
                                y: i32::from(p.y),
                                floor: cue_floor(p.floor)?,
                            })
                        };
                        Some(wire::PresentationEvent {
                            decision_ordinal: 1,
                            emission_ordinal: 1,
                            kind: wire::PresentationEventKind::Missile {
                                from: position(from)?,
                                to: position(to)?,
                                missile_id: u32::from(missile),
                                source,
                            },
                        })
                    }
                    CreatureVisualKind::MeleeDamage {
                        position,
                        attacker,
                        target,
                        damage,
                    } if damage.applied > 0 => damage_text(
                        position,
                        attacker,
                        target,
                        wire::PresentationValueKind::DamageReceived,
                        u64::from(damage.applied),
                        oteryn_protocol_oteryn::damage_element::DamageElement::Physical,
                        CreatureRace::Blood,
                        false,
                    ),
                    CreatureVisualKind::PlayerSwingDamage {
                        position,
                        attacker,
                        target,
                        applied,
                        element,
                        race,
                        perfect_shot,
                    } => damage_text(
                        position,
                        attacker,
                        target,
                        if attacker == session.actor {
                            wire::PresentationValueKind::DamageDealt
                        } else {
                            wire::PresentationValueKind::DamageReceived
                        },
                        applied.get(),
                        element,
                        race,
                        perfect_shot,
                    ),
                    CreatureVisualKind::CompanionDamage {
                        position,
                        attacker,
                        target,
                        applied,
                        element,
                        race,
                        ..
                    } => damage_text(
                        position,
                        attacker,
                        target,
                        wire::PresentationValueKind::DamageOthers,
                        applied.get(),
                        element,
                        race,
                        false,
                    ),
                    _ => None,
                }
            })
            .enumerate()
            .map(|(index, mut event)| {
                event.emission_ordinal = (index + 1) as u32;
                event
            })
            .collect();
        if !events.is_empty() {
            if session.selected_capabilities.contains(290) {
                authority.cast_effects(session.admitted, &events).await;
            }
            let payload = if native_wire {
                oteryn_protocol_oteryn::native_map_cues::encode_native_map_presentation_batch(
                    &events,
                )
            } else {
                wire::encode_presentation_batch(&events)
            }
            .map_err(|error| {
                command::disconnected(
                    "native_cues.refresh.encode_batch",
                    format_args!("{error:?}"),
                )
            })?;
            let revision = session
                .admitted
                .continuity
                .presentation_revision
                .checked_add(1)
                .ok_or_else(|| command::disconnected("native_cues.refresh.revision", "none"))?;
            let sequence = session
                .sequence
                .checked_add(1)
                .ok_or_else(|| command::disconnected("native_cues.refresh.sequence", "none"))?;
            let frame = encode_state_delta(
                session.generation,
                sequence,
                wire::STATE_DOMAIN_WORLD_PRESENTATION,
                session.admitted.continuity.presentation_revision,
                revision,
                if native_wire {
                    oteryn_protocol_oteryn::native_map_cues::DELTA_TYPE_NATIVE_MAP_PRESENTATION_V1
                } else {
                    wire::DELTA_TYPE_WORLD_PRESENTATION_BATCH_V1
                },
                &payload,
            )
            .map_err(|error| {
                command::disconnected(
                    "native_cues.refresh.encode_delta",
                    format_args!("{error:?}"),
                )
            })?;
            write_frame(stream, &frame).await.map_err(|error| {
                command::disconnected(
                    "native_cues.refresh.write_delta",
                    format_args!("{:?}", error.kind()),
                )
            })?;
            session.sequence = sequence;
            session.admitted.continuity.server_sequence = sequence;
            session.admitted.continuity.presentation_revision = revision;
        }
        if let Some(cursor) = effect_cursor {
            session.movement_effect_revision = cursor;
        }
        if let Some(cursor) = visual_cursor {
            session.creature_visual_revision = cursor;
        }
        log_melee_hits(&visuals, session.sequence);
    }
    for (cursor, speech) in speech.into_iter().take(EGRESS_MAX_LINES) {
        let monster_mode = session
            .selected_capabilities
            .contains(wire::CAPABILITY_AMBIENT_SOUND_V1);
        let monster_yells = session
            .selected_capabilities
            .contains(oteryn_protocol_oteryn::chat::CAPABILITY_MONSTER_YELL_V1);
        if let Some(line) = speech_line(&speech, &channel, observer, monster_mode, monster_yells) {
            let encoded = if native_wire {
                oteryn_protocol_oteryn::native_map_cues::encode_native_map_chat_line(&line)
                    .ok()
                    .and_then(|payload| {
                        chat_delta(
                            session.generation,
                            session.sequence,
                            session.admitted.continuity.chat_revision,
                            oteryn_protocol_oteryn::native_map_cues::DELTA_TYPE_NATIVE_MAP_CHAT_LINE_V1,
                            &payload,
                        )
                    })
            } else {
                encode_chat_line(&line)
                    .ok()
                    .and_then(|payload| super::refresh::line_delta(session, payload).ok())
            };
            let Some((sequence, frame, revision)) = encoded else {
                return Err(command::disconnected(
                    "native_cues.refresh.actor_delta",
                    "none",
                ));
            };
            write_frame(stream, &frame).await.map_err(|error| {
                command::disconnected(
                    "native_cues.refresh.write_actor_delta",
                    format_args!("{:?}", error.kind()),
                )
            })?;
            session.sequence = sequence;
            session.admitted.continuity.server_sequence = sequence;
            session.admitted.continuity.chat_revision = revision;
        }
        session.movement_speech_revision = cursor;
    }
    Ok(())
}

fn log_melee_hits(visuals: &[(u64, crate::map::facts::CreatureVisualKind)], server_sequence: u64) {
    use crate::gameplay_transport::format_connection_trace;
    use crate::map::facts::CreatureVisualKind;

    let trace = super::super::diagnostic_connection_trace().map(format_connection_trace);
    for &(visual_sequence, kind) in visuals {
        let CreatureVisualKind::MeleeDamage {
            attacker, damage, ..
        } = kind
        else {
            continue;
        };
        let identity = format_connection_trace(attacker.placement_identity());
        let detail = format!(
            "monster_melee_hit attacker={identity} attacker_generation={} server_sequence={server_sequence} visual_sequence={visual_sequence} target_vitals_revision={} requested={} block_reduction={} armor_reduction={} applied={}",
            attacker.actor_local_generation(),
            damage.vitals_revision,
            damage.requested,
            damage.block_reduction,
            damage.armor_reduction,
            damage.applied,
        );
        let mut line = oteryn_error_codes::Line::new(
            oteryn_error_codes::Level::Warn,
            "gameplay_transport",
            "transport_diagnostic",
        )
        .detail(&detail);
        if let Some(trace) = trace.as_deref() {
            line = line.trace(trace);
        }
        oteryn_error_codes::emit("oteryn-game-server", &line);
    }
}

#[cfg(all(test, not(oteryn_pg_shard_secondary)))]
mod observation_tests {
    use super::*;
    use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
    use crate::gameplay_transport::item_view::ItemViewSnapshotDomain as Domain;
    use oteryn_protocol_oteryn::presentation as wire;

    #[test]
    fn native_observation_pair_preserves_existing_clocked_rows_and_revision() -> Result<(), String>
    {
        let selected = SelectedCapabilities::select(
            &[
                OfferedCapability {
                    id: 6,
                    requires: &[],
                },
                OfferedCapability {
                    id: 23,
                    requires: &[6],
                },
            ],
            &[6, 23],
        )
        .ok_or("negotiated observation")?;
        let mut domains = Vec::new();
        assert!(observation_snapshots(&SelectedCapabilities::NONE, 7, &mut domains).is_ok());
        assert!(domains.is_empty());
        assert!(observation_snapshots(&selected, 7, &mut domains).is_ok());
        assert_eq!(domains.len(), 2);
        let presentation = domains
            .iter()
            .find(|row| row.domain_id == 19)
            .ok_or("presentation domain")?;
        assert_eq!(presentation.revision, 7);
        assert!(presentation.payload.is_empty());
        let cooldowns = domains
            .iter()
            .find(|row| row.domain_id == 20)
            .ok_or("cooldown domain")?;
        assert!(
            wire::decode_actor_cooldowns(&cooldowns.payload)
                .map_err(|error| format!("cooldown codec: {error:?}"))?
                .entries
                .is_empty()
        );
        let existing = vec![
            Domain {
                domain_id: 19,
                revision: 11,
                snapshot_type: 1,
                payload: vec![],
            },
            Domain {
                domain_id: 20,
                revision: 13,
                snapshot_type: 1,
                payload: wire::encode_actor_cooldowns(&wire::ActorCooldowns {
                    server_now_ms: 42,
                    rtt_ms: Some(3),
                    entries: vec![],
                })
                .map_err(|error| format!("cooldown codec: {error:?}"))?,
            },
        ];
        let mut preserved = existing.clone();
        assert!(observation_snapshots(&selected, 99, &mut preserved).is_ok());
        assert_eq!(
            preserved, existing,
            "casting owner rows remain byte-for-byte intact"
        );
        domains.retain(|row| row.domain_id == 20);
        let retained = domains[0].clone();
        assert!(observation_snapshots(&selected, 17, &mut domains).is_ok());
        assert_eq!(
            domains.iter().find(|row| row.domain_id == 20),
            Some(&retained)
        );
        assert_eq!(
            domains
                .iter()
                .find(|row| row.domain_id == 19)
                .ok_or("restored presentation domain")?
                .revision,
            17
        );
        Ok(())
    }
}
