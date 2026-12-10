use super::super::{fixture::Harness, item_forge_fixtures::support::seed_items};
use super::TestResult;
use super::support::{self, runtime::world_interaction as interaction};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_session::ActorPosition;
use std::time::Duration;

#[test]
fn client_e2e_m09_ice_fishing() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::M09)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(
        h,
        &[
            (80, "oteryn:item.tibia.i3483", 1, 0),
            (81, "oteryn:item.tibia.i3492", 2, 0),
        ],
    )
    .await?;
    support::with_step_peer(owner, admitted, async |mut session| {
        let position = ActorPosition { x: 6, ..session.world_spatial().actor_position };
        let (_, appearance, open_revision) = support::object_pose(&session, position)?;
        assert_eq!(appearance, 7236);
        let initial_inventory = session.inventory().ok_or("fishing inventory")?.clone();
        let rod = support::use_tool(&session, position, 3483)?;
        let catch = async {
            for _ in 0..128 {
                let feedback = interaction::send(&mut session, &rod).await?;
                if feedback == "Use with: completed" {
                    return Ok(());
                }
                assert_eq!(feedback, "Use with: nothing to use here");
            }
            Err::<(), Box<dyn std::error::Error>>("no ice catch in 128 commands".into())
        };
        catch.await?;
        // The catch result precedes the inventory update and the map visibility tick.
        let (appearance, revision) = tokio::time::timeout(Duration::from_secs(20), async {
            loop {
                let (_, appearance, revision) = support::object_pose(&session, position)?;
                let inventory = session.inventory().ok_or("fishing inventory")?;
                if revision != open_revision && inventory != &initial_inventory {
                    return Ok::<_, Box<dyn std::error::Error>>((appearance, revision));
                }
                session.wait_for_events(Duration::from_secs(20)).await?;
            }
        })
        .await
        .map_err(|_| "the catch did not publish both the spent hole and inventory")??;
        assert_eq!((appearance, revision), (7237, 1));
        let items = session.inventory().ok_or("fishing inventory")?;
        assert_eq!(items.entries.iter().filter(|item| item.appearance_id == 3492).map(|item| item.count.get()).sum::<u32>(), 1);
        let fish: Vec<_> = items.entries.iter().filter(|item| matches!(item.appearance_id, 7158 | 3580 | 7159 | 3578)).collect();
        assert_eq!(fish.len(), 1);
        assert_eq!(fish[0].count.get(), 1);
        let caught = fish[0].appearance_id;

        let spent = support::use_tool(&session, position, 3483)?;
        assert_eq!(interaction::send(&mut session, &spent).await?, "Use with: nothing to use here");
        assert_eq!(support::object_pose(&session, position)?.2, 1);
        let key = format!("oteryn:item.tibia.i{caught}");
        let balances: (i64, i64) = sqlx::query_as("SELECT coalesce(sum(quantity) FILTER (WHERE definition_production_key=$1),0)::bigint, coalesce(sum(quantity) FILTER (WHERE definition_production_key='oteryn:item.tibia.i3492'),0)::bigint FROM game_item_instances WHERE lifecycle=1")
            .bind(key).fetch_one(&h.pool).await?;
        assert_eq!(balances, (1, 1));
        assert_eq!(support::count(h, "SELECT count(*) FROM game_item_craft_records").await?, 1);
        Ok(())
    }).await
}
