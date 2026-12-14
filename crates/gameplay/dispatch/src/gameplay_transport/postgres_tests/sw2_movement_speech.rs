use super::TestResult;
use super::fixture::{debug, id, join_two};
use crate::foundation::{
    ChannelId, ExactActorRef, GameSessionId, MessageType, WorldId, decode_wire_envelope,
};
use crate::gameplay_transport::{
    capabilities::{BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities},
    connection::{
        AdmissionRefusal, AdmittedSession, FirstEntryOutcome, FreshAdmissionAttempt,
        FreshAdmissionAuthority, IDLE_LIVENESS, SessionContinuity, serve_admitted,
    },
    tcp_tls::read_frame,
};
use crate::map::{facts::MovementSpeech, overlay::TilePos};
use oteryn_protocol_oteryn::{
    chat::{self, ChatLine, line_extended},
    decode_state_delta,
    entity_names::EntityDisplayName,
    world_spatial::{ActorPosition, WorldSpatialObservation},
    world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
};
use std::{cell::Cell, time::Duration};

struct SpeechOwner {
    speech: MovementSpeech,
    baseline_read: Cell<bool>,
}

impl FreshAdmissionAuthority for SpeechOwner {
    async fn admit(
        &self,
        _: FreshAdmissionAttempt<'_>,
    ) -> Result<AdmittedSession, AdmissionRefusal> {
        Err(AdmissionRefusal::Rejected)
    }

    async fn observe(&self, actor: ExactActorRef) -> Option<WorldSpatialObservation> {
        (actor == self.speech.speaker).then_some(WorldSpatialObservation {
            content_generation: [7; 32],
            actor_position: ActorPosition {
                x: i32::from(self.speech.position.x),
                y: i32::from(self.speech.position.y),
                floor: -i16::from(self.speech.position.floor),
            },
        })
    }

    fn observe_movement_speech(&self, after: u64) -> Vec<(u64, MovementSpeech)> {
        if !self.baseline_read.replace(true) || after != 0 {
            return Vec::new();
        }
        vec![(1, self.speech.clone())]
    }
}

#[test]
fn sw2_legacy_movement_speech_sequence_follows_negotiation() -> TestResult {
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .map_err(|error| error.to_string())?
                .block_on(scenario())
                .map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "movement speech thread panicked")?
        .map_err(Into::into)
}

async fn scenario() -> TestResult {
    let world_id = WorldId::decode(&id(42)).map_err(debug)?;
    let channel_id = ChannelId::decode(&id(43)).map_err(debug)?;
    let actor = ExactActorRef::transport_fixture(world_id, channel_id);
    for sequenced in [false, true] {
        let authority = SpeechOwner {
            speech: MovementSpeech {
                speaker: actor,
                position: TilePos {
                    x: 300,
                    y: 300,
                    floor: -7,
                },
                talk_type: 36,
                text: "The winch turns.".into(),
                captured_name: Some(EntityDisplayName::new("Observer").map_err(debug)?),
            },
            baseline_read: Cell::new(false),
        };
        let mut supported = vec![CAPABILITY_WORLD_SPATIAL_ENTITIES, chat::CAPABILITY_CHAT_V1];
        if sequenced {
            supported.push(line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1);
        }
        let selected = SelectedCapabilities::select(BUNDLE_WORLD_OFFERED_CAPABILITIES, &supported)
            .ok_or("chat capability selection")?;
        assert_eq!(
            selected.contains(line_extended::CAPABILITY_CHAT_LINE_SEQUENCE_V1),
            sequenced
        );
        let admitted = AdmittedSession {
            game_session_id: GameSessionId::decode(&id(44)).map_err(debug)?,
            world_id,
            channel_id,
            runtime_actor: Some(actor),
            first_entry: FirstEntryOutcome::Positioned,
            controller: None,
            continuity: SessionContinuity {
                selected_capabilities: selected,
                ..SessionContinuity::FRESH
            },
            item_fence: None,
        };
        let (mut server, mut client) = tokio::io::duplex(128 * 1024);
        let serving =
            async move { serve_admitted(&mut server, admitted, &authority, IDLE_LIVENESS).await };
        let observing = async move {
            loop {
                let frame = read_frame(&mut client).await?;
                let envelope = decode_wire_envelope(&frame).map_err(debug)?;
                if envelope.message_type() != MessageType::StateDelta {
                    continue;
                }
                let delta = decode_state_delta(envelope.payload()).map_err(debug)?;
                if (delta.domain_id, delta.delta_type)
                    != (chat::STATE_DOMAIN_CHAT, chat::DELTA_TYPE_CHAT_LINE_V1)
                {
                    continue;
                }
                let extended =
                    line_extended::decode_chat_line_extended(delta.payload).map_err(debug)?;
                let line_extended::ChatLineBody::Line(line) = extended.body else {
                    return Err("expected a local speech line".into());
                };
                assert!(
                    matches!(&line, ChatLine::Local { text, .. } if text == "The winch turns.")
                );
                assert_eq!(
                    extended.line_sequence,
                    sequenced.then_some(delta.new_revision)
                );
                if !sequenced {
                    assert_eq!(chat::decode_chat_line(delta.payload).map_err(debug)?, line);
                    assert_eq!(delta.payload, chat::encode_chat_line(&line).map_err(debug)?);
                }
                return Ok::<(), Box<dyn std::error::Error>>(());
            }
        };
        let (_, result) =
            tokio::time::timeout(Duration::from_secs(5), join_two(serving, observing)).await?;
        result?;
    }
    Ok(())
}
