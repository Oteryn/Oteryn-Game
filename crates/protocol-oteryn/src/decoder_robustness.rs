//! Shared entry points for the protocol's property test and cargo-fuzz targets.

use crate::{
    Direction, MessageType, Phase, decode_framed_envelope, decode_wire_envelope,
    world_map::MapViewHeader, world_spatial::ActorPosition,
};

fn visit_payload_decoders(
    selector: u64,
    mut visit: impl FnMut(&str, Option<usize>, &mut dyn FnMut(&[u8]) -> bool),
) {
    let flag = |index: usize| selector & (1 << index) != 0;
    let word = (selector >> 8) as u32;
    let capabilities = if flag(7) {
        crate::registered_capabilities::REGISTERED_CAPABILITY_IDS_V1
    } else {
        &[]
    };
    let map_binding = MapViewHeader {
        content_generation: [1; 32],
        bundle_digest: [2; 32],
        reset_epoch: 1,
        origin: ActorPosition {
            x: 0,
            y: 0,
            floor: 7,
        },
        first_visible_floor: 0,
    };
    include!(concat!(env!("OUT_DIR"), "/decoder_inventory.rs"));
    visit("FrameLength::from_prefix", Some(4), &mut |bytes| {
        crate::FrameLength::from_prefix(bytes).is_ok()
    });
    for (name, decode) in [
        (
            "CharacterId::decode",
            crate::CharacterId::decode as fn(&[u8]) -> _,
        ),
        ("WorldId::decode", |bytes| {
            crate::WorldId::decode(bytes).map(|id| crate::CharacterId(*id.as_bytes()))
        }),
        ("ChannelId::decode", |bytes| {
            crate::ChannelId::decode(bytes).map(|id| crate::CharacterId(*id.as_bytes()))
        }),
        ("NodeId::decode", |bytes| {
            crate::NodeId::decode(bytes).map(|id| crate::CharacterId(*id.as_bytes()))
        }),
        ("GameSessionId::decode", |bytes| {
            crate::GameSessionId::decode(bytes).map(|id| crate::CharacterId(*id.as_bytes()))
        }),
    ] {
        visit(name, Some(16), &mut |bytes| decode(bytes).is_ok());
    }
    // Decode both forms at the transport boundary, including the outer framing.
    visit(
        "ObserverEnvelope::is_ingress",
        None,
        &mut crate::spectate::ObserverEnvelope::is_ingress,
    );
    visit("WireEnvelopeView accessors", None, &mut |bytes| {
        let Ok(view) = decode_wire_envelope(bytes).or_else(|_| decode_framed_envelope(bytes))
        else {
            return false;
        };
        let generation = view.connection_generation();
        match view.message_type() {
            MessageType::ClientBootstrap => view.client_bootstrap().is_ok(),
            MessageType::ClientResume => view.client_resume().is_ok(),
            MessageType::LivenessAck => view.liveness_ack(generation).is_ok(),
            MessageType::ClientCommand => {
                let _ = view.client_command_session_id();
                view.client_command(generation).is_ok()
            }
            MessageType::ServerAccepted | MessageType::ServerResumeAccepted => {
                view.reconnect_material().is_ok()
            }
            _ => true,
        }
    });
}

/// Exercise the real envelope ingress for one direction, and the shared payload codecs.
/// The first bytes also select negotiation flags and a message type for deeper ingress.
pub fn exercise(direction: Direction, input: &[u8]) {
    let mut leading = input.iter().copied().chain(std::iter::repeat(0));
    let selector = u64::from_le_bytes(std::array::from_fn(|_| leading.next().unwrap_or(0)));
    visit_payload_decoders(selector, |_, _, decode| {
        let _ = decode(input);
    });
    let Ok(kind) = MessageType::try_from(u32::from(input.first().copied().unwrap_or(0)) % 15 + 1)
    else {
        return;
    };
    if kind.direction() == direction && input.len() <= crate::MAX_WIRE_FRAME_BYTES as usize {
        let admitted = kind.phase() != Phase::Bootstrap;
        let generation = u64::from(admitted);
        let sequence = u64::from(kind.sequencing() == crate::Sequencing::ServerSequenced);
        let envelope = crate::server_frame(kind, generation, sequence, input);
        if let Ok(view) = decode_wire_envelope(&envelope) {
            let _ = view.validate(direction, admitted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn allocation_findings(data: &[u8], selector: u64) -> Vec<String> {
        let mut findings = Vec::new();
        visit_payload_decoders(selector, |name, limit, decode| {
            let info = allocation_counter::measure(|| {
                let _ = decode(data);
            });
            // Owned projections expand bytes into typed entries and Strings. Charge
            // allocation to backed input up to its declared wire cap, with fixed room
            // for bounded per-message tables and the first allocator growth step.
            let backed = data
                .len()
                .min(limit.unwrap_or(crate::MAX_WIRE_FRAME_BYTES as usize));
            let budget = 16_384 + 64 * backed as u64;
            if info.bytes_max > budget || info.bytes_total > budget {
                findings.push(format!(
                    "{name}: peak {} and total {} bytes above {budget}",
                    info.bytes_max, info.bytes_total
                ));
            }
        });
        findings
    }

    proptest! {
        #[test]
        fn arbitrary_bytes_keep_decoder_allocation_bounded(
            data in prop_oneof![
                prop::collection::vec(any::<u8>(), 0..2049),
                (0..2049usize, any::<u8>()).prop_map(|(len, byte)| vec![byte; len]),
                Just(vec![]),
            ],
            selector in any::<u64>(),
        ) {
            let findings = allocation_findings(&data, selector);
            prop_assert!(findings.is_empty(), "{findings:?}");
        }
    }

    #[test]
    fn truncated_count_prefixes_keep_decoder_allocation_bounded() {
        let mut findings = std::collections::BTreeMap::new();
        for high in 0..=u8::MAX {
            for prefix in [[high, high], [high, 0], [0, high]] {
                for finding in allocation_findings(&prefix, 0) {
                    findings
                        .entry(
                            finding
                                .split_once(": peak")
                                .map_or(finding.as_str(), |(name, _)| name)
                                .to_owned(),
                        )
                        .or_insert((prefix, finding));
                }
            }
        }
        assert!(findings.is_empty(), "{findings:?}");
    }

    #[test]
    fn declared_decoder_payload_limits_reject_one_more_byte() {
        visit_payload_decoders(0, |name, limit, decode| {
            if let Some(limit) = limit {
                let excess = vec![0; limit + 1];
                assert!(!decode(&excess), "{name}: accepted more than {limit} bytes");
            }
        });
    }
}
