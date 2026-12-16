use super::atelier_fixtures::fixture as assets;
use super::death_ml_loss_composed_fixtures::{current_fence, production_generation_with_pin};
use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::{native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_stash::StashRequest;
use crate::foundation::{CommandId, CommandRef};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use oteryn_gameplay_items::depot::DEPOT_HARD_ENTRIES;
use oteryn_protocol_oteryn::stash::{StashAction, StashIntent, StashOutcome};

#[test]
fn stash_stows_past_old_limit_with_full_depot() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(|| scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "full depot stash thread panicked")??;
    Ok(())
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "stash_full_depot", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
        let (generation, pin) = production_generation_with_pin(world, "content-1")?;
        publish_native_activation(&h, &pin).await?;
        let active = generation.active().ok_or("active stash generation")?;
        let native = active.native_gameplay().ok_or("native stash content")?;
        let room = pin.qualified_room().clone();
        let deps = Dependencies::with_content(
            pin.into_channel_parts().0,
            room,
            native.spell_book().clone(),
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let session = deps.admitted.game_session_id;
        let fence = current_fence(&owner, session).await?.item_fence();
        assets::prepare(&h).await?;
        assets::small_fragment_stacks(&h, [157, 160, 163], 2).await?;
        sqlx::query(
            "INSERT INTO game_type2_audit_activation VALUES(1,now()) ON CONFLICT DO NOTHING",
        )
        .execute(&h.pool)
        .await?;
        native_asset_revisions(&h, active).await?;

        let stow = async |command, source| -> TestResult<_> {
            let permit = owner.spell_lane_permit().await.map_err(debug)?;
            Ok(h.root
                .stash_conversion(
                    &permit,
                    &authority,
                    &h.node,
                    fence,
                    StashRequest {
                        command: CommandRef::new(session, CommandId::new(command).map_err(debug)?),
                        intent: StashIntent {
                            page: 0,
                            action: StashAction::Stow(
                                std::num::NonZeroU64::new(1).ok_or("stash handle")?,
                            ),
                        },
                        wire: None,
                        source: Some(id(source)),
                        row_open: true,
                        access_refusal: None,
                    },
                    native,
                    &NativeItemWeights(native),
                )
                .await
                .map_err(debug)?)
        };
        assert_eq!(stow(1, 160).await?.outcome, StashOutcome::Committed);

        let limit = i64::from(DEPOT_HARD_ENTRIES);
        super::depot_capacity_fixture::fill(&h.pool, fence.character_id, id(157), limit).await?;
        // Seed historical stock at the old threshold while retaining the real ledger link.
        let old_threshold = limit * 100;
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica")
            .execute(&mut *tx)
            .await?;
        let adjusted = sqlx::query(
            "WITH balance AS (
                UPDATE game_character_stash_balances SET quantity=$1 RETURNING last_entry_id
             )
             UPDATE game_character_stash_entries SET amount=$1, quantity_after=$1
             WHERE entry_id IN (SELECT last_entry_id FROM balance)",
        )
        .bind(old_threshold)
        .execute(&mut *tx)
        .await?;
        assert_eq!(adjusted.rows_affected(), 1);
        tx.commit().await?;

        let receipt = stow(2, 157).await?;
        assert_eq!(receipt.outcome, StashOutcome::Committed);
        assert_eq!(receipt.stowed_quantity, 2);
        let persisted: (i64, i64) = sqlx::query_as(
            "SELECT quantity, (SELECT count(*) FROM game_item_character_depot_locations)
             FROM game_character_stash_balances",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(persisted, (old_threshold + 2, limit));
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        eprintln!("POSTGRES_CASE_COMPLETED stash_stows_past_old_limit_with_full_depot");
        Ok(())
    })
}
