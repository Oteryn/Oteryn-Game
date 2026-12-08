use super::CLIENT_SUPPORTED_CAPABILITIES;
use oteryn_protocol_oteryn::{
    ChannelId, CharacterId, ClientBootstrapValue, FoundationProtocolError, GameSessionId,
    ServerAcceptedValue, WorldId, decode_wire_envelope, encode_client_bootstrap,
    encode_server_accepted,
};

#[test]
fn native_advertisement_is_bootstrap_encodable_and_dependency_closed()
-> Result<(), FoundationProtocolError> {
    assert!(
        CLIENT_SUPPORTED_CAPABILITIES
            .windows(2)
            .all(|pair| pair[0] < pair[1]),
        "native capabilities must be strictly ascending without duplicates"
    );
    let id = |last: u8| {
        let mut bytes = [1; 16];
        bytes[6] = 0x70;
        bytes[8] = 0x80;
        bytes[15] = last;
        bytes
    };
    let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id(1))?,
        admission_material: b"native-advertisement-regression",
        client_build_id: "native-advertisement-regression",
        supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
    })?;
    assert_eq!(
        decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities,
        CLIENT_SUPPORTED_CAPABILITIES
    );
    assert!(
        decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities
            .contains(
                &oteryn_protocol_oteryn::cyclopedia_tracker::CAPABILITY_CYCLOPEDIA_TRACKER_V1
            )
    );
    assert!(
        decode_wire_envelope(&bootstrap)?
            .client_bootstrap()?
            .supported_capabilities
            .contains(
                &oteryn_protocol_oteryn::refusal_detail::CAPABILITY_COMMAND_REFUSAL_DETAIL_V1
            ),
        "native bootstrap omitted COMMAND_REFUSAL_DETAIL_V1"
    );
    // The real acceptance encoder additionally checks registration and every
    // transitive registry prerequisite when the full advertisement is selected.
    encode_server_accepted(&ServerAcceptedValue {
        game_session_id: GameSessionId::decode(&id(2))?,
        world_id: WorldId::decode(&id(3))?,
        channel_id: ChannelId::decode(&id(4))?,
        connection_generation: 1,
        current_server_sequence: 0,
        next_command_id: 1,
        schema_revision: 1,
        selected_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
    })?;
    Ok(())
}

#[test]
fn srvcat_bootstrap_advertises_extensions_and_gates_world_queries()
-> Result<(), FoundationProtocolError> {
    let mut id = [1u8; 16];
    id[6] = 0x70;
    id[8] = 0x80;
    let bootstrap = encode_client_bootstrap(&ClientBootstrapValue {
        schema_revision: 1,
        character_id: CharacterId::decode(&id)?,
        admission_material: b"srvcat-bootstrap-regression",
        client_build_id: "srvcat-bootstrap-regression",
        supported_capabilities: CLIENT_SUPPORTED_CAPABILITIES,
    })?;
    let envelope = decode_wire_envelope(&bootstrap)?;
    let supported = envelope.client_bootstrap()?.supported_capabilities;
    for capability in [505, 506, 507] {
        assert!(
            supported.contains(&capability),
            "native bootstrap omitted {capability}"
        );
    }
    assert_eq!(
        super::gated_routes()
            .find(|(capability, _, _)| *capability == 507)
            .map(|(_, commands, _)| commands),
        Some(&[6244, 6245][..])
    );
    Ok(())
}
