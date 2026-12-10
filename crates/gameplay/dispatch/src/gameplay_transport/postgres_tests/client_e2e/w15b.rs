use super::super::{
    client_e2e_combat_wait::for_client_state, client_e2e_runtime::play_selected,
    death_ml_loss_composed_fixtures::production_input_with_source,
};
use super::{Case, Harness, TestResult, debug, entry_chest, settle, writes};
use crate::content::{ContentActivationController, NativeEntryContentPin};
use crate::foundation::WorldId;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn client_e2e_w15b_quest_chest_reward_and_second_claim_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    settle(
        "client_e2e_w15b_quest_chest_reward_and_second_claim_refusal",
        Case::ClientChest,
    )
}

pub(super) fn indexed_generation(
    world: WorldId,
) -> TestResult<(ContentActivationController, NativeEntryContentPin)> {
    use sha2::Digest;

    let mut input = production_input_with_source("content-1", None)?;
    let keys = input.item_keys.as_mut().ok_or("native Item keys")?;
    let mut index: serde_json::Value = serde_json::from_slice(&keys.bytes)?;
    let mut records: Vec<(String, String)> = serde_json::from_value(index["records"].take())?;
    records.extend(
        [entry_chest::BACKPACK_ITEM, entry_chest::REWARD_ITEM]
            .map(|item| (item.into(), entry_chest::DEFINITION_REVISION.into())),
    );
    records.sort_unstable();
    index["records"] = serde_json::to_value(records)?;
    keys.bytes = serde_json::to_vec(&index)?;
    keys.sha256 = sha2::Sha256::digest(&keys.bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    crate::content::native_gameplay::test_support::try_activate_input(world, &input).map_err(debug)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    play_selected(owner, admitted, async |mut peer| {
        assert!(
            peer.inventory()
                .ok_or("initial backpack")?
                .entries
                .is_empty()
        );
        let chest = entry_chest::PLACEMENT.as_bytes();
        assert_eq!(
            peer.use_object(chest, 0).await?.disposition,
            UseDisposition::Committed
        );
        for_client_state(&mut peer, "quest chest reward inventory", |peer| {
            peer.inventory().is_some_and(|inventory| !inventory.entries.is_empty())
        })
        .await?;
        let contents = peer.inventory().ok_or("reward backpack")?.entries.clone();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0].count.get(), entry_chest::REWARD_COUNT);
        assert_eq!(writes(h).await?, (1, 1, 1, 1, 1));

        assert_eq!(
            peer.use_object(chest, 0).await?.disposition,
            UseDisposition::NothingToUse
        );
        // A subsequent reply follows all effects of the second claim.
        assert_eq!(
            peer.use_object(chest, 0).await?.disposition,
            UseDisposition::NothingToUse
        );
        assert_eq!(
            peer.inventory()
                .ok_or("backpack after duplicate claim")?
                .entries,
            contents
        );
        assert_eq!(writes(h).await?, (1, 1, 1, 1, 1));
        Ok(())
    })
    .await?;
    Ok(())
}
