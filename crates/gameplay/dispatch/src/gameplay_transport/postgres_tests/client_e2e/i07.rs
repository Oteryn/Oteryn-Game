use super::super::fixture::{Harness, id};
use super::TestResult;
use super::support::{self, Case, count, item_ref, send_command, with_step_peer};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_ui::quick_loot::{Action, Panel, QuickLootFilterMode, apply_result, request};

#[test]
fn client_e2e_i07_quick_loot_filter_is_visible_and_refuses_full_list() -> TestResult {
    support::scenario(Case::I07)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let gold = item_ref(owner, "oteryn:item.tibia.i3031")?.get();
    let platinum = item_ref(owner, "oteryn:item.tibia.i3035")?.get();
    with_step_peer(owner, admitted, async |mut client| {
        let mut panel = Panel { selected: true, ..Default::default() };
        let mode = QuickLootFilterMode::Skip;
        let command = request(&mut panel, Action::Add { mode, definition: gold }).ok_or("loot filter edit")?;
        apply_result(&mut panel, &send_command(&mut client, &command).await?);
        assert_eq!(panel.feedback, "Confirmed by the server");
        assert_eq!(panel.active_filter_mode, Some(mode));
        assert_eq!(panel.skipped, [gold].into());
        assert_eq!(count(h, "SELECT count(*) FROM game_character_quick_loot_filters WHERE item_production_key='oteryn:item.tibia.i3031' AND NOT accepted").await?, 1);
        let mut tx = h.pool.begin().await?;
        sqlx::query("SET LOCAL session_replication_role=replica").execute(&mut *tx).await?;
        sqlx::query("INSERT INTO game_character_quick_loot_filters(character_id,accepted,item_production_key) SELECT encode($1,'hex')::uuid,false,'oteryn:item.tibia.i'||(500000+n)::text FROM generate_series(1,2047) n").bind(id(41).as_slice()).execute(&mut *tx).await?;
        tx.commit().await?;

        let command = request(&mut panel, Action::Add { mode, definition: platinum }).ok_or("overflowing loot filter edit")?;
        apply_result(&mut panel, &send_command(&mut client, &command).await?);
        assert_eq!(panel.feedback, "Loot request refused or invalid reply; try again");
        assert_eq!(panel.skipped, [gold].into());
        assert_eq!(count(h, "SELECT count(*) FROM game_character_quick_loot_filters").await?, 2048);
        assert_eq!(count(h, "SELECT count(*) FROM game_character_quick_loot_filters WHERE item_production_key='oteryn:item.tibia.i3035'").await?, 0);
        Ok(())
    }).await
}
