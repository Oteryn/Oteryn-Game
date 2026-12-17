use super::*;
use crate::gameplay_transport::format_connection_trace;
use crate::gameplay_transport::item_view::ItemViewSnapshotDomain;
use crate::gameplay_transport::spell_cooldowns as owner;
use oteryn_error_codes::{FieldValue, Level, Line};
use oteryn_protocol_oteryn::presentation as wire;
pub(super) use owner::CooldownFeed;

pub(super) async fn snapshot<A: FreshAdmissionAuthority>(
    authority: &A,
    admitted: &AdmittedSession,
    feed: Option<&mut CooldownFeed>,
    rows: &mut [ItemViewSnapshotDomain],
) -> Result<(), ServeEnd> {
    if !admitted
        .continuity
        .selected_capabilities
        .contains(wire::CAPABILITY_PRESENTATION_V1)
    {
        return Ok(());
    }
    // Decision A: the native-House recovery decision this waits on keeps its
    // transport-decision bound (as in vitals) before the socket fence starts.
    let deadlines = crate::gameplay_transport::connection::join_leaf_wait(
        crate::durability::ROOT_RECOVERY_WINDOW,
        feed.ok_or(ServeEnd::Disconnected)?.take_snapshot(),
    )
    .await
    .flatten()
    .ok_or(ServeEnd::Disconnected)?;
    let row = rows
        .iter_mut()
        .find(|row| row.domain_id == wire::STATE_DOMAIN_ACTOR_COOLDOWNS)
        .ok_or_else(|| command::disconnected("cooldowns.snapshot.domain", "none"))?;
    row.revision = admitted.continuity.cooldown_revision;
    row.payload =
        owner::payload(&deadlines, authority.cooldown_clock_us(), true, None).map_err(|error| {
            command::disconnected(
                "cooldowns.snapshot.encode_payload",
                format_args!("{error:?}"),
            )
        })?;
    Ok(())
}

pub(super) fn frames<A: FreshAdmissionAuthority>(
    authority: &A,
    feed: Option<&CooldownFeed>,
    next: &mut SessionContinuity,
    cast_revision: Option<u64>,
) -> Result<Vec<Vec<u8>>, ServeEnd> {
    let generation = next.connection_generation;
    let Some(feed) = feed else {
        return Ok(Vec::new());
    };
    let Some(committed) = feed.take(generation, cast_revision) else {
        return Ok(Vec::new());
    };
    let rescued = committed
        .rescued
        .filter(|(revision, _)| next.vitals_revision != 0 && *revision > next.vitals_revision);
    let mut frames = Vec::new();
    if let Some(deadlines) = committed.deadlines {
        let sparse = next
            .selected_capabilities
            .contains(wire::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1);
        let delta_type = if sparse && rescued.is_some() {
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_WITH_VITALS_V1
        } else if sparse {
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1
        } else {
            wire::DELTA_TYPE_ACTOR_COOLDOWNS_V1
        };
        let revision = next
            .cooldown_revision
            .checked_add(1)
            .ok_or_else(|| command::disconnected("cooldowns.frames.revision", "none"))?;
        let sequence = next
            .server_sequence
            .checked_add(1)
            .ok_or_else(|| command::disconnected("cooldowns.frames.sequence", "none"))?;
        let now_us = authority.cooldown_clock_us();
        #[cfg(test)]
        let now_us = owner::TEST_PUBLICATION_DELAY_US
            .try_with(|delay| {
                now_us.saturating_add(delay.load(std::sync::atomic::Ordering::Relaxed))
            })
            .unwrap_or(now_us);
        let payload = owner::payload(&deadlines, now_us, !sparse, Some(&committed.started))
            .map_err(|error| {
                command::disconnected("cooldowns.frames.encode_payload", format_args!("{error:?}"))
            })?;
        frames.push(
            encode_state_delta(
                generation,
                sequence,
                wire::STATE_DOMAIN_ACTOR_COOLDOWNS,
                next.cooldown_revision,
                revision,
                delta_type,
                &payload,
            )
            .map_err(|error| {
                command::disconnected("cooldowns.frames.encode_delta", format_args!("{error:?}"))
            })?,
        );
        next.server_sequence = sequence;
        next.cooldown_revision = revision;
        if !committed.commits.is_empty() {
            let session = format_connection_trace(*feed.game_session_id.as_bytes());
            let trace = crate::gameplay_transport::connection::diagnostic_connection_trace()
                .map(format_connection_trace);
            for ((kind, id), commit) in committed.commits {
                let Some(&deadline) = deadlines.get(&(kind, id)) else {
                    continue;
                };
                if !sparse && deadline <= now_us && !committed.started.contains(&(kind, id)) {
                    continue;
                }
                let field = match kind {
                    wire::ActorCooldownKind::Spell => "spell_deadline_us",
                    wire::ActorCooldownKind::Group => "group_deadline_us",
                };
                let mut line = Line::new(Level::Info, "gameplay_transport", "cooldown_publication")
                    .field("session", FieldValue::Token(&session))
                    .field("generation", FieldValue::U64(generation))
                    .field("command_id", FieldValue::U64(commit.command_id))
                    .field("server_sequence", FieldValue::U64(sequence))
                    .field("commit_clock_us", FieldValue::U64(commit.clock_us))
                    .field("publication_clock_us", FieldValue::U64(now_us))
                    .field("cooldown_id", FieldValue::U64(u64::from(id)))
                    .field(field, FieldValue::U64(deadline));
                if let Some(trace) = trace.as_deref() {
                    line = line.trace(trace);
                }
                oteryn_error_codes::emit("oteryn-game-server", &line);
            }
        }
    }
    if let Some((revision, value)) = rescued {
        let (sequence, frame) = vitals_delta(
            generation,
            next.server_sequence,
            next.vitals_revision,
            revision,
            &value,
            next.selected_capabilities
                .contains(oteryn_protocol_oteryn::actor_spell::CAPABILITY_DEATH_OCCURRENCE_V1),
        )
        .ok_or_else(|| command::disconnected("cooldowns.frames.rescue_vitals", "none"))?;
        next.server_sequence = sequence;
        next.vitals_revision = revision;
        frames.push(frame);
    }
    Ok(frames)
}

pub(super) async fn write_batch<S: AsyncWrite + Unpin>(
    stream: &mut S,
    frames: &[Vec<u8>],
    result: Option<&[u8]>,
) -> Result<(), ServeEnd> {
    if frames.is_empty() {
        if let Some(frame) = result {
            write_frame(stream, frame).await.map_err(|error| {
                command::disconnected(
                    "cooldowns.write_batch.write_frame",
                    format_args!("{:?}", error.kind()),
                )
            })?;
        }
        return Ok(());
    }
    let mut bytes = Vec::new();
    for frame in frames.iter().map(Vec::as_slice).chain(result) {
        let length = u32::try_from(frame.len())
            .ok()
            .and_then(|length| crate::foundation::FrameLength::new(length).ok())
            .ok_or_else(|| command::disconnected("cooldowns.write_batch.frame_length", "none"))?;
        bytes.extend_from_slice(&length.to_prefix());
        bytes.extend_from_slice(frame);
    }
    tokio::time::timeout(IDLE_LIVENESS.interval, async {
        use tokio::io::AsyncWriteExt;
        #[cfg(test)]
        if crate::gameplay_transport::tcp_tls::FAIL_FRAME_WRITE
            .try_with(|fail| frames.iter().any(|frame| fail(frame)))
            .unwrap_or(false)
        {
            return Err((
                "cooldowns.write_batch.write_all",
                std::io::ErrorKind::BrokenPipe.into(),
            ));
        }
        #[cfg(test)]
        if crate::gameplay_transport::tcp_tls::STALL_FRAME_WRITE
            .try_with(|stall| frames.iter().any(|frame| stall(frame)))
            .unwrap_or(false)
        {
            std::future::pending::<()>().await;
        }
        stream
            .write_all(&bytes)
            .await
            .map_err(|error| ("cooldowns.write_batch.write_all", error))?;
        stream
            .flush()
            .await
            .map_err(|error| ("cooldowns.write_batch.flush", error))
    })
    .await
    .map_err(|_| {
        crate::gameplay_transport::tcp_tls::record_write_timeout();
        command::disconnected("cooldowns.write_batch.timeout", "Elapsed")
    })?
    .map_err(|(source, error)| {
        crate::gameplay_transport::tcp_tls::record_write_failure(&error);
        command::disconnected(source, format_args!("{:?}", error.kind()))
    })
}

pub(super) async fn refresh<S: AsyncWrite + Unpin, A: FreshAdmissionAuthority>(
    stream: &mut S,
    authority: &A,
    session: &mut ServeState,
) -> Result<(), ServeEnd> {
    let frames = frames(
        authority,
        session.cooldowns.as_ref(),
        &mut session.admitted.continuity,
        None,
    )?;
    session.sequence = session.admitted.continuity.server_sequence;
    write_batch(stream, &frames, None).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::durability::item_transfer::CurrentCharacterItemFence;
    use crate::foundation::{CharacterId, CharacterLease, ConnectionGeneration};
    use crate::gameplay_transport::actor_spell::{self, ChannelSpellStates};
    use oteryn_simulation_determinism::SemanticTimeMicros;

    const COMMIT_US: u64 = 2_000_123;
    const PUBLICATION_US: u64 = 2_200_456;

    struct PublicationClock;

    impl FreshAdmissionAuthority for PublicationClock {
        async fn admit(
            &self,
            _: FreshAdmissionAttempt<'_>,
        ) -> Result<AdmittedSession, AdmissionRefusal> {
            Err(AdmissionRefusal::Rejected)
        }

        fn cooldown_clock_us(&self) -> u64 {
            PUBLICATION_US
        }
    }

    #[test]
    fn sparse_cooldown_publication_logs_authoritative_deadlines() -> Result<(), String> {
        use actor_spell::tests::{FACTS, runtime_with_player};

        let debug = |error: &dyn std::fmt::Debug| format!("{error:?}");
        let (mut runtime, actor, game_session_id) = runtime_with_player(0x73);
        let character_id =
            CharacterId::decode(game_session_id.as_bytes()).map_err(|e| debug(&e))?;
        let lease = CharacterLease::new(character_id, 1).map_err(|e| debug(&e))?;
        runtime
            .bind_attacker_lease(actor, game_session_id, lease)
            .map_err(|e| debug(&e))?;
        let mut next = SessionContinuity::FRESH;
        let offered = crate::gameplay_transport::native_cue_offer::offered(
            crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
            true,
        );
        next.selected_capabilities =
            crate::gameplay_transport::capabilities::SelectedCapabilities::select(
                &offered,
                &[
                    6,
                    wire::CAPABILITY_PRESENTATION_V1,
                    wire::CAPABILITY_ACTOR_COOLDOWN_DELTAS_V1,
                ],
            )
            .ok_or("sparse cooldown selection")?;
        let generation = next.connection_generation;
        let binding = runtime.binding();
        let admitted = AdmittedSession {
            game_session_id,
            world_id: binding.world_id(),
            channel_id: binding.channel_id().ok_or("channel scope")?,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: next,
            item_fence: Some(CurrentCharacterItemFence {
                character_id: crate::domain::CharacterId::from_bytes(*character_id.as_bytes())
                    .map_err(|e| debug(&e))?,
                game_session_id,
                connection_generation: ConnectionGeneration::new(generation)
                    .map_err(|e| debug(&e))?,
                character_lease_generation: lease.generation(),
                runtime_scope: binding.runtime_scope(),
                scope_ownership_generation: binding.scope_generation(),
            }),
        };
        let book = crate::spell::cast::v1_spell_book()?;
        let intent = actor_spell::SpellCastIntent {
            spell: std::num::NonZeroU32::MIN,
            target: actor_spell::SpellTarget::None,
            aim_at_target: false,
        };
        let (spell, _) = book.source_indexed(intent.spell).ok_or("cast spell")?;
        let group = spell.groups.first().ok_or("cast group")?;
        let now = SemanticTimeMicros::from_micros(COMMIT_US);
        let mut states = ChannelSpellStates::default();
        let facts = crate::spell::cast::CharacterCastFacts {
            level: spell.level,
            ..FACTS
        };
        states
            .initialize(&runtime, actor, game_session_id, facts, (0, 0), now)
            .ok_or("spell state")?;
        let feed = states
            .subscribe_cooldowns(&runtime, actor, admitted, &book)
            .ok_or("cooldown subscription")?;

        let cast = actor_spell::cast_in_channel(
            &runtime,
            &mut states,
            &book,
            actor,
            game_session_id,
            19,
            &intent,
            now,
        );
        assert_eq!(cast.disposition, actor_spell::SpellCastDisposition::Cast);
        let spell_deadline = COMMIT_US + spell.cooldown_micros;
        let group_deadline = COMMIT_US + group.cooldown_micros;

        let mut batch = None;
        let logs = oteryn_error_codes::capture(|| {
            batch = Some(frames(&PublicationClock, Some(&feed), &mut next, None));
        });
        let batch = batch
            .ok_or("publication called")?
            .map_err(|_| "cooldown publication")?;
        assert_eq!(batch.len(), 1);
        let envelope =
            oteryn_protocol_oteryn::decode_wire_envelope(&batch[0]).map_err(|e| debug(&e))?;
        let delta = oteryn_protocol_oteryn::decode_state_delta(envelope.payload())
            .map_err(|e| debug(&e))?;
        assert_eq!(delta.delta_type, wire::DELTA_TYPE_ACTOR_COOLDOWNS_SPARSE_V1);
        let decoded = wire::decode_actor_cooldowns(delta.payload).map_err(|e| debug(&e))?;
        assert_eq!(decoded.server_now_ms, 0);
        assert_eq!(decoded.entries.len(), 2);
        for entry in decoded.entries {
            let deadline = match entry.kind {
                wire::ActorCooldownKind::Spell => spell_deadline,
                wire::ActorCooldownKind::Group => group_deadline,
            };
            assert_eq!(
                entry.expires_at_ms,
                (deadline - PUBLICATION_US).div_ceil(1000)
            );
        }

        let session =
            crate::gameplay_transport::format_connection_trace(*game_session_id.as_bytes());
        assert_eq!(logs.len(), 2, "{logs:?}");
        for line in &logs {
            for field in [
                "event=cooldown_publication".to_owned(),
                format!("session={session}"),
                format!("generation={generation}"),
                "command_id=19".to_owned(),
                format!("server_sequence={}", next.server_sequence),
                format!("commit_clock_us={COMMIT_US}"),
                format!("publication_clock_us={PUBLICATION_US}"),
            ] {
                assert!(line.split_whitespace().any(|part| part == field), "{line}");
            }
        }
        assert!(
            logs.iter()
                .any(|line| line.contains(&format!("spell_deadline_us={spell_deadline}")))
        );
        assert!(
            logs.iter()
                .any(|line| line.contains(&format!("group_deadline_us={group_deadline}")))
        );
        Ok(())
    }
}
