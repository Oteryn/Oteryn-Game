use crate::quick_loot::{
    CAPABILITY_QUICK_LOOT_TARGET_HANDLES, COMMAND_TYPE_QUICK_LOOT_V2, QuickLootRequest,
    QuickLootTargetVersion, QuickLootWireError, encode_quick_loot_target_request,
};
use oteryn_client_runtime::server_mechanic::ServerMechanicCommand;

pub(crate) fn request(
    version: QuickLootTargetVersion,
    request: &QuickLootRequest,
) -> Result<ServerMechanicCommand, QuickLootWireError> {
    Ok(ServerMechanicCommand {
        capability: CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
        command_type: COMMAND_TYPE_QUICK_LOOT_V2,
        payload: encode_quick_loot_target_request(version, request)?,
    })
}

#[cfg(test)]
#[test]
fn target_request_round_trips_on_command_6253() -> Result<(), Box<dyn std::error::Error>> {
    use crate::quick_loot::{
        QuickLootAction, decode_quick_loot_target_request, encode_target_handle,
    };
    use oteryn_client_runtime::inventory::ItemHandle;

    let handle = ItemHandle::new(7).ok_or("item handle")?;
    let wire = QuickLootRequest {
        action: QuickLootAction::Click,
        corpse: Some(encode_target_handle(handle)),
        category: None,
        recipient: None,
        recipient_id: None,
        fallback_to_main: false,
        filter_mode: None,
        filter_definition_ref: None,
    };
    for version in [QuickLootTargetVersion::V1, QuickLootTargetVersion::V2] {
        let command = request(version, &wire).map_err(|error| format!("{error:?}"))?;
        assert_eq!(
            (command.capability, command.command_type),
            (
                CAPABILITY_QUICK_LOOT_TARGET_HANDLES,
                COMMAND_TYPE_QUICK_LOOT_V2
            )
        );
        assert_eq!(
            decode_quick_loot_target_request(&command.payload).map_err(|e| format!("{e:?}"))?,
            (version, wire)
        );
    }
    // A UUID is not a session handle: the target grammar refuses it.
    let uuid = QuickLootRequest {
        corpse: Some([9; 16]),
        ..wire
    };
    assert!(request(QuickLootTargetVersion::V1, &uuid).is_err());
    Ok(())
}
