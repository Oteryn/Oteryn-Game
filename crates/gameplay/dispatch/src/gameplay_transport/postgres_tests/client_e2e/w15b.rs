use std::time::Duration;

use super::super::source_boss_handoff_fixtures::with_client_peer;
use super::{Case, Harness, TestResult, entry_chest, settle, writes};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn client_e2e_w15b_quest_chest_reward_and_second_claim_refusal() -> TestResult {
    settle(
        "client_e2e_w15b_quest_chest_reward_and_second_claim_refusal",
        Case::ClientChest,
    )
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    with_client_peer(owner, admitted, async |mut peer| {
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
        peer.service_liveness(Duration::from_millis(250)).await?;
        let contents = peer.inventory().ok_or("reward backpack")?.entries.clone();
        assert_eq!(contents.len(), 1);
        assert_eq!(contents[0].count.get(), entry_chest::REWARD_COUNT);
        assert_eq!(writes(h).await?, (1, 1, 1, 1, 1));

        assert_eq!(
            peer.use_object(chest, 0).await?.disposition,
            UseDisposition::NothingToUse
        );
        peer.service_liveness(Duration::from_millis(250)).await?;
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
