use super::{BackpackEntry, ConfiscationParams, Owner, Uuid, plan_confiscation};
use oteryn_admin_contracts::{Request, Target};
use serde_json::Value;

const REQUEST: &str =
    include_str!("../../../docs/contracts/admin-control/v1/fixtures/gpo-9/request.json");
const PREVIEW: &str =
    include_str!("../../../docs/contracts/admin-control/v1/fixtures/gpo-9/preview.json");
const SNAPSHOT: &str =
    include_str!("../../../docs/contracts/admin-control/v1/fixtures/gpo-9/snapshot.json");

#[test]
fn confiscation_owner_produces_the_pinned_preview() -> Result<(), Box<dyn std::error::Error>> {
    let request: Request = serde_json::from_str(REQUEST)?;
    let params = ConfiscationParams::decode(&request.params)
        .map_err(|code| format!("unexpected fixture refusal {code:?}"))?;
    let snapshot: Value = serde_json::from_str(SNAPSHOT)?;
    let (_, target, character_revision, backpack, backpack_placement, backpack_revision, entries): (
        String, Target, String, String, String, String, Vec<BackpackEntry>,
    ) = serde_json::from_value(snapshot["inventory_revision_input"].clone())?;
    assert_eq!(target, request.target);
    let owner = Owner {
        character_revision,
        backpack: Some(backpack),
        backpack_placement: Some(backpack_placement),
        backpack_revision: Some(backpack_revision),
        lease_generation: serde_json::from_value(snapshot["lease_generation"].clone())?,
        in_session: false,
    };
    let character = Uuid::parse_str(target.character_id.as_deref().ok_or("missing character")?)?;
    let preview = plan_confiscation(&request, character, params, &owner, &entries)
        .map_err(|error| format!("unexpected owner refusal {error:?}"))?;
    assert_eq!(
        serde_json::to_value(preview)?,
        serde_json::from_str::<Value>(PREVIEW)?
    );
    Ok(())
}
