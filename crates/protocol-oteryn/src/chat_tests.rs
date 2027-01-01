#![allow(clippy::expect_used)]

use serde_json::Value;

use std::num::NonZeroU64;

use super::*;

const PROTOCOL_REGISTRY: &str = crate::PROTOCOL_OTERYN_V1_REGISTRY_JSON;
const RESOURCE_REGISTRY: &str = crate::RESOURCE_LIMITS_REGISTRY_JSON;
const SCHEMA_PATH: &str = "docs/contracts/protocol-oteryn/v1/chat_v1.proto";
const SCHEMA: &str = include_str!("../../../docs/contracts/protocol-oteryn/v1/chat_v1.proto");

fn text(bytes: usize) -> String {
    "a".repeat(bytes)
}

fn local_line(name: usize, body: usize) -> ChatLine {
    ChatLine::Local {
        speaker: ChatSpeaker {
            identity: [0xab; ENTITY_IDENTITY_BYTES],
            generation: NonZeroU64::MAX,
        },
        speaker_name: text(name),
        mode: ChatSpeechMode::Whisper,
        text: text(body),
        position: ActorPosition {
            x: i32::MIN,
            y: i32::MIN,
            floor: 15,
        },
    }
}

fn round_trip_intent(intent: &ChatIntent) -> Vec<u8> {
    let bytes = encode_chat_intent(intent).expect("encode");
    assert_eq!(&decode_chat_intent(&bytes).expect("decode"), intent);
    bytes
}

fn round_trip_line(line: &ChatLine) -> Vec<u8> {
    let bytes = encode_chat_line(line).expect("encode");
    assert_eq!(&decode_chat_line(&bytes).expect("decode"), line);
    bytes
}

#[test]
fn server_owned_mount_voice_cannot_be_forged_as_player_intent() {
    let mut line = local_line(4, 5);
    if let ChatLine::Local { mode, .. } = &mut line {
        *mode = ChatSpeechMode::MonsterSay;
    }
    round_trip_line(&line);
    assert!(
        encode_chat_intent(&ChatIntent::Say {
            mode: ChatSpeechMode::MonsterSay,
            text: "Groar".into(),
        })
        .is_err()
    );
    assert!(decode_chat_intent(&[0x0a, 5, 8, 4, 0x12, 1, b'x']).is_err());
}

#[test]
fn monster_yells_are_server_only_and_keep_the_legacy_fallback() {
    let mut line = local_line(4, 5);
    let yell = ChatSpeechMode::MonsterYell;
    if let ChatLine::Local { mode, .. } = &mut line {
        *mode = yell;
    }
    round_trip_line(&line);
    assert!(
        encode_chat_intent(&ChatIntent::Say {
            mode: yell,
            text: "Roar!".into()
        })
        .is_err()
    );
    assert!(decode_chat_intent(&[0x0a, 5, 8, 5, 0x12, 1, b'x']).is_err());
    assert_eq!(yell.for_listener(true, true), yell);
    assert_eq!(yell.for_listener(true, false), ChatSpeechMode::MonsterSay);
    assert_eq!(yell.for_listener(false, false), ChatSpeechMode::Say);
}

#[test]
fn intents_round_trip_and_the_private_message_is_the_byte_bound() {
    let say = ChatIntent::Say {
        mode: ChatSpeechMode::Say,
        text: "hi".to_owned(),
    };
    // 0a 06 | 08 01 | 12 02 'h' 'i'
    assert_eq!(
        round_trip_intent(&say),
        [0x0a, 0x06, 0x08, 0x01, 0x12, 0x02, b'h', b'i']
    );
    assert_eq!(
        round_trip_intent(&ChatIntent::OpenRoom(ChatRoom::Advertising)),
        [0x22, 0x02, 0x08, 0x04]
    );
    assert_eq!(
        round_trip_intent(&ChatIntent::CloseRoom(ChatRoom::World)),
        [0x2a, 0x02, 0x08, 0x01]
    );
    round_trip_intent(&ChatIntent::Room {
        room: ChatRoom::Help,
        text: text(MAX_CHAT_TEXT_BYTES),
    });
    let private = ChatIntent::Private {
        recipient_name: text(MAX_CHAT_NAME_BYTES),
        text: text(MAX_CHAT_TEXT_BYTES),
    };
    assert_eq!(round_trip_intent(&private).len(), MAX_CHAT_INTENT_BYTES);
    let yell = ChatIntent::Say {
        mode: ChatSpeechMode::Yell,
        text: "😀".repeat(255),
    };
    round_trip_intent(&yell);
}

#[test]
fn intents_outside_the_bounds_are_refused_in_both_directions() {
    for intent in [
        ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: text(MAX_CHAT_TEXT_BYTES + 1),
        },
        ChatIntent::Private {
            recipient_name: text(MAX_CHAT_NAME_BYTES + 1),
            text: "x".to_owned(),
        },
    ] {
        assert_eq!(
            encode_chat_intent(&intent),
            Err(ChatWireError::LimitExceeded)
        );
    }
    assert_eq!(
        encode_chat_intent(&ChatIntent::Say {
            mode: ChatSpeechMode::Say,
            text: String::new(),
        }),
        Err(ChatWireError::Malformed)
    );
    // 1,021 bytes of text inside a say intent.
    let mut oversized = vec![0x0a, 0x82, 0x08, 0x08, 0x01, 0x12, 0xfd, 0x07];
    oversized.extend(std::iter::repeat_n(b'a', 1_021));
    assert_eq!(
        decode_chat_intent(&oversized),
        Err(ChatWireError::LimitExceeded)
    );
    let mut too_long = vec![0u8; MAX_CHAT_INTENT_BYTES + 1];
    too_long[0] = 0x0a;
    assert_eq!(
        decode_chat_intent(&too_long),
        Err(ChatWireError::LimitExceeded)
    );
}

#[test]
fn malformed_intents_fail_closed() {
    for payload in [
        &[][..],                                                       // empty oneof
        &[0x0a, 0x02, 0x08, 0x01],                                     // say without text
        &[0x0a, 0x05, 0x08, 0x00, 0x12, 0x01, b'x'],                   // mode 0
        &[0x0a, 0x05, 0x08, 0x04, 0x12, 0x01, b'x'],                   // unknown mode
        &[0x0a, 0x03, 0x12, 0x01, b'x'],                               // say without mode
        &[0x0a, 0x04, 0x08, 0x01, 0x12, 0x00],                         // empty text
        &[0x0a, 0x05, 0x08, 0x01, 0x12, 0x01, 0xff],                   // invalid UTF-8
        &[0x22, 0x02, 0x08, 0x09], // unknown room (5..8 require 259)
        &[0x22, 0x00],             // open_room without room
        &[0x22, 0x05, 0x08, 0x01, 0x12, 0x01, b'x'], // text on open_room
        &[0x12, 0x05, 0x08, 0x01, 0x12, 0x01, b'x'], // private with an enum, no name
        &[0x22, 0x02, 0x08, 0x01, 0x22, 0x02, 0x08, 0x02], // two intents
        &[0x32, 0x02, 0x08, 0x01], // field 6
        &[0x08, 0x01],             // varint at the top level
        &[0x0a, 0x08, 0x08, 0x01, 0x08, 0x01, 0x12, 0x01, b'x', 0x00], // repeated mode, junk
    ] {
        assert_eq!(
            decode_chat_intent(payload),
            Err(ChatWireError::Malformed),
            "{payload:02x?}"
        );
    }
}

#[test]
fn results_carry_a_wait_only_with_muted_and_exhausted() {
    for (result, bytes) in [
        (
            ChatIntentResult {
                disposition: ChatDisposition::Ok,
                wait_seconds: 0,
            },
            vec![0x08, 0x01],
        ),
        (
            ChatIntentResult {
                disposition: ChatDisposition::Muted,
                wait_seconds: MAX_CHAT_WAIT_SECONDS,
            },
            vec![0x08, 0x02, 0x10, 0x80, 0x0a],
        ),
        (
            ChatIntentResult {
                disposition: ChatDisposition::Rejected,
                wait_seconds: 0,
            },
            vec![0x08, 0x09],
        ),
    ] {
        let encoded = encode_chat_intent_result(&result).expect("encode");
        assert_eq!(encoded, bytes);
        assert_eq!(decode_chat_intent_result(&encoded), Ok(result));
    }
    let refused = [
        (ChatDisposition::Muted, 0, ChatWireError::Malformed),
        (ChatDisposition::Exhausted, 0, ChatWireError::Malformed),
        (ChatDisposition::Ok, 5, ChatWireError::Malformed),
        (
            ChatDisposition::Exhausted,
            MAX_CHAT_WAIT_SECONDS + 1,
            ChatWireError::LimitExceeded,
        ),
    ];
    for (disposition, wait_seconds, error) in refused {
        let result = ChatIntentResult {
            disposition,
            wait_seconds,
        };
        assert_eq!(encode_chat_intent_result(&result), Err(error));
    }
    for payload in [
        &[][..],
        &[0x08, 0x00],
        &[0x08, 0x0c],
        &[0x08, 0x02],
        &[0x08, 0x01, 0x10, 0x01],
        &[0x08, 0x01, 0x18, 0x01],
    ] {
        assert_eq!(
            decode_chat_intent_result(payload),
            Err(ChatWireError::Malformed),
            "{payload:02x?}"
        );
    }
}

#[test]
fn the_room_set_is_eight_bits_for_the_public_channel_extension() {
    let mut rooms = ChatRoomSet::default();
    assert_eq!(encode_chat_rooms(rooms), Vec::<u8>::new());
    assert_eq!(decode_chat_rooms(&[]), Ok(rooms));
    for room in ChatRoom::ALL {
        rooms.insert(room);
    }
    let all = encode_chat_rooms(rooms);
    // S04c adds four gated rooms without changing the original room ids.
    assert_eq!(all, [0x08, 0xff, 0x01]);
    assert!(all.len() <= MAX_CHAT_ROOMS_BYTES);
    assert_eq!(decode_chat_rooms(&all), Ok(rooms));
    rooms.remove(ChatRoom::English);
    assert!(!rooms.contains(ChatRoom::English));
    assert!(rooms.contains(ChatRoom::Advertising));
    assert_eq!(encode_chat_rooms(rooms), [0x08, 0xfd, 0x01]);
    // A ninth room bit exceeds extended CHAT0-RL-07; an unknown field is malformed.
    for payload in [
        &[0x08, 0x80, 0x02][..],
        &[0x08, 0xff, 0x02],
        &[0x08, 0x80, 0x04],
    ] {
        assert_eq!(
            decode_chat_rooms(payload),
            Err(ChatWireError::LimitExceeded),
            "{payload:02x?}"
        );
    }
    assert_eq!(
        decode_chat_rooms(&[0x10, 0x01]),
        Err(ChatWireError::Malformed)
    );
}

#[test]
fn lines_round_trip_and_the_local_line_is_the_byte_bound() {
    assert_eq!(
        round_trip_line(&local_line(MAX_CHAT_NAME_BYTES, MAX_CHAT_TEXT_BYTES)).len(),
        MAX_CHAT_LINE_BYTES
    );
    let at_origin = ChatLine::Local {
        speaker: ChatSpeaker {
            identity: [1; ENTITY_IDENTITY_BYTES],
            generation: NonZeroU64::MIN,
        },
        speaker_name: "Bob".to_owned(),
        mode: ChatSpeechMode::Say,
        text: "hi".to_owned(),
        position: ActorPosition {
            x: 0,
            y: 0,
            floor: 0,
        },
    };
    // An empty position is still present on a local line.
    assert!(round_trip_line(&at_origin).ends_with(&[0x42, 0x00]));
    assert_eq!(
        round_trip_line(&ChatLine::Private {
            speaker_name: "Bob".to_owned(),
            text: "hi".to_owned(),
        }),
        [
            0x08, 0x02, 0x22, 0x03, b'B', b'o', b'b', 0x3a, 0x02, b'h', b'i'
        ]
    );
    round_trip_line(&ChatLine::Room {
        room: ChatRoom::World,
        speaker_name: text(MAX_CHAT_NAME_BYTES),
        text: text(MAX_CHAT_TEXT_BYTES),
    });
    assert_eq!(round_trip_line(&ChatLine::Dropped), [0x08, 0x04]);
}

#[test]
fn lines_with_fields_of_another_kind_or_out_of_bounds_are_refused() {
    assert_eq!(
        encode_chat_line(&local_line(MAX_CHAT_NAME_BYTES + 1, 1)),
        Err(ChatWireError::LimitExceeded)
    );
    assert_eq!(
        encode_chat_line(&local_line(1, MAX_CHAT_TEXT_BYTES + 1)),
        Err(ChatWireError::LimitExceeded)
    );
    let mut underground = local_line(1, 1);
    if let ChatLine::Local { position, .. } = &mut underground {
        position.floor = 16;
    }
    assert_eq!(
        encode_chat_line(&underground),
        Err(ChatWireError::Malformed)
    );
    let private = [0x08, 0x02, 0x22, 0x01, b'B', 0x3a, 0x01, b'x'];
    let mut with_mode = private.to_vec();
    with_mode.extend([0x28, 0x01]);
    let mut with_room = private.to_vec();
    with_room.extend([0x30, 0x01]);
    let mut dropped_with_text = vec![0x08, 0x04];
    dropped_with_text.extend([0x3a, 0x01, b'x']);
    for payload in [
        &[][..],
        &[0x08, 0x00],
        &[0x08, 0x05],
        &[0x08, 0x02, 0x22, 0x01, b'B'], // private without text
        &[0x08, 0x02, 0x3a, 0x01, b'x'], // private without name
        &[0x08, 0x03, 0x22, 0x01, b'B', 0x3a, 0x01, b'x'], // room without room
        &[0x08, 0x01, 0x22, 0x01, b'B', 0x28, 0x01, 0x3a, 0x01, b'x'], // local without identity
        &[0x08, 0x02, 0x08, 0x02, 0x22, 0x01, b'B', 0x3a, 0x01, b'x'], // repeated kind
        &with_mode,
        &with_room,
        &dropped_with_text,
    ] {
        assert_eq!(
            decode_chat_line(payload),
            Err(ChatWireError::Malformed),
            "{payload:02x?}"
        );
    }
    let mut short_identity = encode_chat_line(&local_line(1, 1)).expect("line");
    // 08 01 | 12 10 <16 bytes>: shorten the identity to 15 bytes.
    short_identity[3] = 0x0f;
    short_identity.remove(4);
    assert_eq!(
        decode_chat_line(&short_identity),
        Err(ChatWireError::Malformed)
    );
    // A local speaker is an actor: its generation is never zero or absent.
    let local = encode_chat_line(&local_line(1, 1)).expect("line");
    let generation_at = 2 + 2 + ENTITY_IDENTITY_BYTES;
    assert_eq!(local[generation_at], 0x18);
    let mut zero_generation = local[..generation_at].to_vec();
    zero_generation.extend([0x18, 0x00]);
    zero_generation.extend(&local[generation_at + 11..]);
    let mut no_generation = local[..generation_at].to_vec();
    no_generation.extend(&local[generation_at + 11..]);
    for payload in [zero_generation, no_generation] {
        assert_eq!(decode_chat_line(&payload), Err(ChatWireError::Malformed));
    }
    let mut oversized = vec![0u8; MAX_CHAT_LINE_BYTES + 1];
    oversized[0] = 0x08;
    assert_eq!(
        decode_chat_line(&oversized),
        Err(ChatWireError::LimitExceeded)
    );
}

/// The IDs are registered exactly once, under these names, with the codecs' bounds; the proto
/// states the same messages and bounds.
#[test]
fn registries_bind_the_chat_wire_ids_and_limits() {
    let protocol: Value = serde_json::from_str(PROTOCOL_REGISTRY).expect("protocol registry");
    let only = |section: &str, id: u32| {
        let matches: Vec<&Value> = protocol[section]
            .as_array()
            .expect(section)
            .iter()
            .filter(|entry| entry["id"] == id)
            .collect();
        assert_eq!(matches.len(), 1, "{section} {id} registered once");
        matches[0].clone()
    };

    let capability = only("capabilities", CAPABILITY_CHAT_V1);
    assert_eq!(capability["name"], "CHAT_V1");
    assert_eq!(capability["offered"], true, "offered since CHAT-WIRE-1");
    assert_eq!(
        capability["command_types"],
        serde_json::json!([COMMAND_TYPE_CHAT_INTENT, super::console::COMMAND])
    );
    assert_eq!(
        capability["state_domains"],
        serde_json::json!([STATE_DOMAIN_CHAT])
    );

    let command = only("command_types", COMMAND_TYPE_CHAT_INTENT);
    assert_eq!(command["name"], "CHAT_INTENT");
    assert_eq!(command["capability"], CAPABILITY_CHAT_V1);
    assert_eq!(
        command["payload_schema"],
        format!("{SCHEMA_PATH}#ChatIntentV1")
    );
    assert_eq!(
        command["result_schema"],
        format!("{SCHEMA_PATH}#ChatIntentResultV1")
    );
    assert_eq!(command["max_payload_bytes"], MAX_CHAT_INTENT_BYTES as u64);
    assert_eq!(
        command["max_result_payload_bytes"],
        MAX_CHAT_RESULT_BYTES as u64
    );

    let domain = only("state_domains", STATE_DOMAIN_CHAT);
    assert_eq!(domain["name"], "CHAT");
    assert_eq!(domain["capability"], CAPABILITY_CHAT_V1);
    let types = |section: &str| -> Vec<(u64, String, String, u64)> {
        domain[section]
            .as_array()
            .expect(section)
            .iter()
            .map(|entry| {
                (
                    entry["id"].as_u64().expect("id"),
                    entry["name"].as_str().expect("name").to_owned(),
                    entry["payload_schema"].as_str().expect("schema").to_owned(),
                    entry["max_payload_bytes"].as_u64().expect("bound"),
                )
            })
            .collect()
    };
    let schema = |message: &str| format!("{SCHEMA_PATH}#{message}");
    assert_eq!(
        types("delta_types"),
        [
            (
                u64::from(DELTA_TYPE_CHAT_LINE_V1),
                "CHAT_LINE_DELTA_V1".to_owned(),
                schema("ChatLineV1"),
                // WU26 capabilities 493, 495 and 496 extend the line; without them it keeps
                // `MAX_CHAT_LINE_BYTES`.
                line_extended::MAX_CHAT_LINE_EXTENDED_BYTES as u64
            ),
            (
                u64::from(DELTA_TYPE_CHAT_ROOMS_V1),
                "CHAT_ROOMS_DELTA_V1".to_owned(),
                schema("ChatRoomsV1"),
                MAX_CHAT_ROOMS_BYTES as u64
            ),
            (
                u64::from(private_channel::DELTA_TYPE_CHAT_CHANNEL_LIST_V1),
                "CHAT_CHANNEL_LIST_DELTA_V1".to_owned(),
                schema("ChatChannelListV1"),
                // WU26 capabilities 494 and 495 extend the list; without them it keeps
                // `MAX_CHAT_CHANNEL_LIST_BYTES`.
                private_channel_extended::MAX_CHAT_CHANNEL_LIST_EXTENDED_BYTES as u64
            ),
            // S19 adds negotiated typing updates to the existing CHAT revision stream.
            (
                u64::from(crate::player_typing::DELTA_TYPE_PLAYER_TYPING_V1),
                "PLAYER_TYPING_DELTA_V1".to_owned(),
                "docs/contracts/protocol-oteryn/v1/player-typing-v1.md#update".to_owned(),
                crate::player_typing::MAX_UPDATE_BYTES as u64
            ),
            // VIP presence shares CHAT; its delta requires negotiated capability 258.
            (
                u64::from(crate::vip_presence::DELTA_TYPE_VIP_PRESENCE_V1),
                "VIP_PRESENCE_DELTA_V1".to_owned(),
                "docs/contracts/protocol-oteryn/v1/vip-presence-v1.proto#VipPresenceBatchV1"
                    .to_owned(),
                crate::vip_presence::MAX_BYTES as u64
            ),
            (
                u64::from(crate::native_map_cues::DELTA_TYPE_NATIVE_MAP_CHAT_LINE_V1),
                "NATIVE_MAP_CHAT_LINE_V1".to_owned(),
                "docs/contracts/protocol-oteryn/v1/native-map-cues-v1.md#native-local-chat"
                    .to_owned(),
                MAX_CHAT_LINE_BYTES as u64
            ),
        ]
    );
    assert_eq!(
        types("snapshot_types"),
        [
            (
                u64::from(SNAPSHOT_TYPE_CHAT_V1),
                "CHAT_SNAPSHOT_V1".to_owned(),
                schema("ChatRoomsV1"),
                MAX_CHAT_ROOMS_BYTES as u64
            ),
            (
                u64::from(guild_room::SNAPSHOT_TYPE_GUILD_CHAT_V1),
                "GUILD_CHAT_SNAPSHOT_V1".to_owned(),
                schema("GuildChatSnapshotV1"),
                guild_room::MAX_GUILD_CHAT_SNAPSHOT_BYTES as u64
            )
        ]
    );

    for message in [
        "ChatSayV1",
        "ChatPrivateV1",
        "ChatRoomLineV1",
        "ChatRoomRefV1",
        "ChatIntentV1",
        "ChatIntentResultV1",
        "ChatRoomsV1",
        "ChatPositionV1",
        "ChatLineV1",
        "ChatChannelListV1",
    ] {
        assert!(
            SCHEMA.contains(&format!("message {message} {{")),
            "{message}"
        );
    }
    for bound in [
        MAX_CHAT_INTENT_BYTES,
        MAX_CHAT_RESULT_BYTES,
        MAX_CHAT_ROOMS_BYTES,
        MAX_CHAT_LINE_BYTES,
        private_channel::MAX_CHAT_CHANNEL_LIST_BYTES,
        line_extended::MAX_CHAT_LINE_EXTENDED_BYTES,
        private_channel_extended::MAX_CHAT_CHANNEL_LIST_EXTENDED_BYTES,
    ] {
        assert!(
            SCHEMA.contains(&format!("At most {bound} bytes")),
            "{bound}"
        );
    }
    assert!(SCHEMA.contains(&format!("1..={MAX_CHAT_WAIT_SECONDS}")));
    assert!(SCHEMA.contains(&format!("1..={MAX_CHAT_TEXT_BYTES} bytes")));
    assert!(SCHEMA.contains(&format!("1..={MAX_CHAT_NAME_BYTES} bytes")));

    let resources: Value = serde_json::from_str(RESOURCE_REGISTRY).expect("resource registry");
    let entries = resources["entries"].as_array().expect("entries");
    let limit = |id: &str| {
        let matches: Vec<&Value> = entries.iter().filter(|entry| entry["id"] == id).collect();
        assert_eq!(matches.len(), 1, "{id} registered once");
        matches[0]["hard_maximum"].as_u64()
    };
    assert_eq!(limit("CHAT0-RL-01"), Some(MAX_CHAT_TEXT_BYTES as u64));
    assert_eq!(limit("CHAT0-RL-01A"), Some(255));
    assert_eq!(limit("CHAT1-RL-01"), Some(MAX_CHAT_NAME_BYTES as u64));
    assert_eq!(limit("CHAT0-RL-07"), Some(MAX_CHAT_OPEN_ROOMS as u64));
    assert_eq!(
        limit("CHATPM-RL-01"),
        Some(private_channel::MAX_PRIVATE_CHANNEL_INVITES as u64)
    );
    assert_eq!(
        limit("CHATPM-RL-02"),
        Some(private_channel::MAX_INVITED_PRIVATE_CHANNELS as u64)
    );
}

#[test]
fn fuzz_decode_chat_intent() {
    crate::decoder_fuzz_support::codec(
        "decode_chat_intent",
        |rng| {
            let text = "é".repeat((rng.below(100) + 1) as usize);
            match rng.below(5) {
                0 => ChatIntent::Say {
                    mode: *rng.pick(&[
                        ChatSpeechMode::Say,
                        ChatSpeechMode::Whisper,
                        ChatSpeechMode::Yell,
                    ]),
                    text,
                },
                1 => ChatIntent::Private {
                    recipient_name: "Al".into(),
                    text,
                },
                2 => ChatIntent::Room {
                    room: *rng.pick(&ChatRoom::ALL),
                    text,
                },
                3 => ChatIntent::OpenRoom(*rng.pick(&ChatRoom::ALL)),
                _ => ChatIntent::CloseRoom(*rng.pick(&ChatRoom::ALL)),
            }
        },
        decode_chat_intent,
        |v| encode_chat_intent(v).expect("intent"),
    );
}

#[test]
fn fuzz_decode_chat_intent_result() {
    crate::decoder_fuzz_support::codec(
        "decode_chat_intent_result",
        |rng| {
            let disposition = *rng.pick(&ChatDisposition::ALL);
            ChatIntentResult {
                disposition,
                wait_seconds: if disposition.waits() {
                    (rng.below(1280) + 1) as u32
                } else {
                    0
                },
            }
        },
        decode_chat_intent_result,
        |v| encode_chat_intent_result(v).expect("result"),
    );
}

#[test]
fn fuzz_decode_chat_rooms() {
    crate::decoder_fuzz_support::codec(
        "decode_chat_rooms",
        |rng| ChatRoomSet(rng.below(256) as u8),
        decode_chat_rooms,
        |v| encode_chat_rooms(*v),
    );
}

#[test]
fn fuzz_decode_chat_line() {
    crate::decoder_fuzz_support::codec(
        "decode_chat_line",
        |rng| match rng.below(4) {
            0 => local_line((rng.below(120) + 1) as usize, (rng.below(100) + 1) as usize),
            1 => ChatLine::Private {
                speaker_name: "Al".into(),
                text: "é".repeat((rng.below(100) + 1) as usize),
            },
            2 => ChatLine::Room {
                room: *rng.pick(&ChatRoom::ALL),
                speaker_name: "Al".into(),
                text: "hi".into(),
            },
            _ => ChatLine::Dropped,
        },
        decode_chat_line,
        |v| encode_chat_line(v).expect("line"),
    );
}

#[test]
fn party_chat_roundtrips_and_refuses_empty_or_duplicate_text() {
    let intent = ChatIntent::Party {
        text: "party only".into(),
    };
    assert_eq!(
        decode_chat_intent(&encode_chat_intent(&intent).expect("encode")).expect("decode"),
        intent
    );
    assert!(
        encode_chat_intent(&ChatIntent::Party {
            text: String::new()
        })
        .is_err()
    );
    assert!(decode_chat_intent(&[114, 6, 10, 1, b'a', 10, 1, b'b']).is_err());
    let line = ChatLine::Party {
        speaker_name: "Leader".into(),
        text: "hello".into(),
    };
    assert_eq!(
        decode_chat_line(&encode_chat_line(&line).expect("encode")).expect("decode"),
        line
    );
}

#[test]
fn party_chat_line_bounds_and_alien_fields_fail_closed() {
    let line = ChatLine::Party {
        speaker_name: text(MAX_CHAT_NAME_BYTES),
        text: text(MAX_CHAT_TEXT_BYTES),
    };
    let encoded = encode_chat_line(&line).expect("bounded");
    assert!(encoded.len() <= MAX_CHAT_LINE_BYTES);
    assert_eq!(decode_chat_line(&encoded).expect("bounded"), line);
    for suffix in [&[104, 1][..], &[48, 1][..], &[98, 0][..]] {
        let mut alien = encoded.clone();
        alien.extend_from_slice(suffix);
        assert!(decode_chat_line(&alien).is_err());
    }
    assert!(
        encode_chat_line(&ChatLine::Party {
            speaker_name: String::new(),
            text: "hi".into()
        })
        .is_err()
    );
    assert!(
        encode_chat_line(&ChatLine::Party {
            speaker_name: "Leader".into(),
            text: String::new()
        })
        .is_err()
    );
}
