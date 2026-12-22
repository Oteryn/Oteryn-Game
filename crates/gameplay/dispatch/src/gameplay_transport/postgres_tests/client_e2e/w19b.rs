use std::num::NonZeroU32;

use super::super::client_e2e_combat_wait as combat_wait;
use super::{Case, Harness, TestResult, run_case};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_dev_client::client_runtime::world_interaction::{self, Action, Command, Target};

#[test]
fn client_e2e_w19b_seed_planting_and_commit_refusal() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_case(Case::Client)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    [seed, pot, planted]: [NonZeroU32; 3],
) -> TestResult {
    sqlx::raw_sql("CREATE FUNCTION ce2e_plant_rollback() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN RAISE EXCEPTION 'fixture rollback' USING ERRCODE='25P04'; END $$;
        CREATE CONSTRAINT TRIGGER ce2e_plant_rollback AFTER INSERT ON game_item_consume_transform_records DEFERRABLE INITIALLY DEFERRED FOR EACH ROW EXECUTE FUNCTION ce2e_plant_rollback();")
        .execute(&h.pool).await?;
    super::super::source_boss_handoff_fixtures::with_client_peer(owner, admitted, async |mut peer| {
        let inventory = |peer: &oteryn_session::Session<tokio::io::DuplexStream>| -> TestResult<_> {
            Ok(peer.inventory().ok_or("planting backpack")?.entries.clone())
        };
        let before = inventory(&peer)?;
        let source = before.iter().find(|item| item.item_definition_ref == seed).ok_or("visible seed")?;
        let pot = before.iter().find(|item| item.item_definition_ref == pot).ok_or("visible pot")?;
        let command = Command { action: Action::UseOn(source.handle), target: Target::Item(pot.handle), selection: None };
        let refused = world_interaction::send(&mut peer, &command).await?;
        assert!(matches!(refused.as_str(), "Use with refused" | "Use with: refused"), "{refused}");
        assert_eq!(inventory(&peer)?, before);
        let receipts = || sqlx::query_scalar::<_, i64>("SELECT count(*) FROM game_item_consume_transform_records WHERE recipe='oteryn:planting.ice-flower'").fetch_one(&h.pool);
        assert_eq!(receipts().await?, 0);
        sqlx::query("DROP TRIGGER ce2e_plant_rollback ON game_item_consume_transform_records").execute(&h.pool).await?;

        assert_eq!(world_interaction::send(&mut peer, &command).await?, "Use with: completed");
        combat_wait::for_client_state(&mut peer, "planted pot", |peer| {
            inventory(peer).is_ok_and(|items| {
                items.len() == 2
                    && [seed, planted].iter().all(|definition| {
                        items.iter().any(|item| item.item_definition_ref == *definition && item.count.get() == 1)
                    })
            })
        })
        .await?;
        let after = inventory(&peer)?;
        assert_eq!(after.len(), 2);
        for definition in [seed, planted] {
            assert!(after.iter().any(|item| item.item_definition_ref == definition && item.count.get() == 1));
        }
        assert_eq!(receipts().await?, 1);
        Ok(())
    }).await?;
    Ok(())
}
