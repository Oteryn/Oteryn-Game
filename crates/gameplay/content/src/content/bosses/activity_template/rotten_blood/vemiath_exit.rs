//! Crystal rotten_vemiath.lua:18 -> actual pinned OTBM Teleport34111 attribute8.
//! Both coordinates stay explicit. A caller cannot supply another destination.
use super::*;
use std::sync::OnceLock;
fn capture_matches() -> bool {
    static VERIFIED: OnceLock<bool> = OnceLock::new();
    *VERIFIED.get_or_init(|| {
        let Ok(data) = ROTTEN_LAYOUT.as_ref() else {
            return false;
        };
        let exit = &data.vemiath;
        let Ok(capture) =
            serde_json::from_slice::<serde_json::Value>(PinnedActivitySourceRoom::Vemiath.bytes())
        else {
            return false;
        };
        let Some(tiles) = capture["tiles"].as_array() else {
            return false;
        };
        let Some(raw) = tiles
            .iter()
            .find(|tile| tile["source_position"] == serde_json::json!(exit.raw))
        else {
            return false;
        };
        let Some(target) = tiles
            .iter()
            .find(|tile| tile["source_position"] == serde_json::json!(exit.destination))
        else {
            return false;
        };
        let teleport = raw["items"].as_array().is_some_and(|items| {
            items.iter().any(|item| {
                item["server_item_id"] == exit.teleport
                    && item["depth"] == 0
                    && item["attributes"]["dest"] == serde_json::json!(exit.destination)
            })
        });
        let stack = target["items"].as_array().is_some_and(|items| {
            items.len() == 2
                && items[0]["server_item_id"] == exit.stack[0]
                && items[1]["server_item_id"] == exit.stack[1]
                && items
                    .iter()
                    .all(|item| item["depth"] == 0 && item["attributes"] == serde_json::json!({}))
        });
        teleport
            && stack
            && capture["source_revision"] == CRYSTAL_REVISION
            && capture["source_closure"].as_array().is_some_and(|closure| {
                closure.iter().any(|source| {
                    source["path"] == "data-global/world/world.otbm"
                        && source["git_blob"] == "e61658ec0ab7b70ec35025ae969426d6fc57ae75"
                })
            })
    })
}
pub(super) fn qualify(
    room: &QualifiedNativeEntryRoom,
    raw: LogicalCell,
    resolved: LogicalCell,
) -> Result<LogicalCell, ActivityTemplateRefusal> {
    use ActivityTemplateRefusal as R;
    let exit = &ROTTEN_LAYOUT
        .as_ref()
        .map_err(|_| R::InvalidSourceCapture)?
        .vemiath;
    if [raw.x, raw.y, raw.z] != exit.raw
        || [resolved.x, resolved.y, resolved.z] != exit.destination
        || !capture_matches()
    {
        return Err(R::InvalidSourceCapture);
    }
    // The room's sealed role already proves every source tile/stack/attribute
    // against its actual Bundle. The destination additionally must be KNOWN
    // walkable; the raw unsupported Teleport tile remains honestly blocked.
    if room
        .movement_cells()
        .index()
        .lookup(room.movement_cells().scope(), resolved)
        .ok()
        != Some(crate::content::CollisionClass::Walkable)
    {
        return Err(R::UnknownPlacement);
    }
    Ok(resolved)
}
