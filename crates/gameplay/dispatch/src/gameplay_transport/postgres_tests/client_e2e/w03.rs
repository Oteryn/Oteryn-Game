use std::{future::Future, pin::Pin, time::Duration};

use super::super::{ComposedFreshAdmission, fixture::Harness};
use super::{Case, TestResult, run_case};
use crate::gameplay_transport::connection::AdmittedSession;
use oteryn_client_ui::boss_rewards::{BossRewardsPanel, Intent, apply_result, panel_text, request};
use oteryn_dev_client::client_runtime::boss_rewards::{self, boss_rewards as wire};

#[test]
fn client_e2e_w03_reward_collection_and_full_backpack_refusal() -> TestResult {
    run_case(Case::ClientCollection(exercise))
}

fn exercise<'a>(
    h: &'a Harness,
    owner: &'a ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    death: [u8; 16],
) -> Pin<Box<dyn Future<Output = TestResult> + 'a>> {
    Box::pin(async move {
        super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
            let mut panel = BossRewardsPanel {
                selected: peer.is_selected(wire::CAPABILITY_BOSS_REWARDS_V1),
                death,
                ..Default::default()
            };
            let command = request(&mut panel, Intent::Browse).ok_or("browse reward chest")?;
            assert!(apply_result(&mut panel, &boss_rewards::send(&mut peer, &command).await?));
            assert_eq!(panel.browse.as_ref().ok_or("visible rewards")?.rows.len(), 4);
            let mut inventory = peer.inventory().ok_or("initial inventory")?.entries.clone();
            assert_eq!(inventory.len(), 17);
            for (accepted, message) in [(true, "Moved 3. 1 remaining."), (false, "There is no room in your backpack")] {
                let command = request(&mut panel, Intent::CollectGroup).ok_or("collect reward chest")?;
                assert_eq!(apply_result(&mut panel, &boss_rewards::send(&mut peer, &command).await?), accepted);
                assert!(panel_text(&panel).contains(message));
                peer.service_liveness(Duration::from_millis(100)).await?;
                let items = &peer.inventory().ok_or("inventory after collection")?.entries;
                assert_eq!(items.len(), 20);
                if accepted {
                    inventory.clone_from(items);
                } else {
                    assert_eq!(items, &inventory);
                }
                let row: (i64, i32) = sqlx::query_as(
                    "SELECT (SELECT count(*) FROM game_boss_reward_item_collections),item_count FROM game_character_boss_reward_chests",
                ).fetch_one(&h.pool).await?;
                assert_eq!(row, (3, 1));
            }
            Ok(())
        }).await?;
        Ok(())
    })
}
