use crate::quick_loot::{Panel, QuickLootTargetVersion};

/// The target grammar of command 6253: the V2 suffix only once capability 800 is selected.
pub(crate) fn target_version(panel: &Panel) -> QuickLootTargetVersion {
    if panel.v2_selected {
        QuickLootTargetVersion::V2
    } else {
        QuickLootTargetVersion::V1
    }
}

#[cfg(test)]
#[test]
fn v2_suffix_follows_negotiation() -> Result<(), Box<dyn std::error::Error>> {
    use crate::quick_loot::{
        Action, decode_quick_loot_target_request, decode_target_handle, encode_target_handle,
    };
    use oteryn_client_runtime::inventory::ItemHandle;

    let handle = ItemHandle::new(42).ok_or("item handle")?;
    for (v2_selected, expected) in [
        (false, QuickLootTargetVersion::V1),
        (true, QuickLootTargetVersion::V2),
    ] {
        let mut panel = Panel {
            selected: true,
            handles_selected: true,
            v2_selected,
            ..Panel::default()
        };
        assert_eq!(target_version(&panel), expected);
        let command =
            crate::quick_loot::request(&mut panel, Action::Item(handle)).ok_or("target command")?;
        assert_eq!(command.capability, 799);
        assert_eq!(command.command_type, 6253);
        let (version, wire) = decode_quick_loot_target_request(&command.payload)
            .map_err(|error| format!("{error:?}"))?;
        assert_eq!(version, expected);
        assert_eq!(wire.corpse, Some(encode_target_handle(handle)));
        assert_eq!(wire.corpse.and_then(decode_target_handle), Some(handle));
    }
    Ok(())
}
