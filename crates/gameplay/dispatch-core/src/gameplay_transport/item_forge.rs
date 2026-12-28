//! Core part of `gameplay_transport::item_forge`, moved unchanged from `oteryn-gameplay-dispatch`.

use oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_FORGE_DUST_QUERY;
use oteryn_protocol_oteryn::item_forge::COMMAND_TYPE_ITEM_FORGE;

pub fn is_command(command_type: u32) -> bool {
    matches!(
        command_type,
        COMMAND_TYPE_ITEM_FORGE | COMMAND_TYPE_FORGE_DUST_QUERY
    )
}
