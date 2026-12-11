use super::super::{fixture::Harness, item_forge_fixtures::support::seed_items};
use super::TestResult;
use super::support::{
    self,
    runtime::{imbue, world_interaction},
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use imbue::imbuement::{ImbuementAction, ImbuementRequest};
use oteryn_client_ui::imbue as ui;

#[test]
fn client_e2e_p21_imbuement_scroll_and_occupied_slot() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(support::Case::P21)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    seed_items(
        h,
        &[
            (80, "oteryn:item.tibia.i3264", 1, 0),
            (81, "oteryn:item.tibia.i53769", 1, 0),
        ],
    )
    .await?;
    support::play_selected(owner, admitted, async |mut session| {
        let sword = support::carried_handle_by_appearance(&session, 3264)?;
        let scroll = support::carried_handle_by_appearance(&session, 53769)?;
        let command = world_interaction::Command {
            action: world_interaction::Action::UseOn(scroll), target: world_interaction::Target::Item(sword), selection: None,
        };
        assert_eq!(world_interaction::send(&mut session, &command).await?, "Use with: completed");
        let mut panel = ui::ImbuePanel { selected: true, item: Some(sword), ..Default::default() };
        let query = imbue::ImbueCommand(ImbuementRequest { item: sword, action: ImbuementAction::Query });
        ui::apply_result(&mut panel, &imbue::send(&mut session, &query).await?);
        let window = panel.window.clone().ok_or("imbuement window")?;
        assert_eq!(window.applied.len(), 1);
        assert_eq!((window.applied[0].slot, window.applied[0].family, window.applied[0].tier), (0, 1, 1));
        let apply = imbue::ImbueCommand(ImbuementRequest { item: sword, action: ImbuementAction::Apply { slot: 0, imbuement: 0 } });
        ui::apply_result(&mut panel, &imbue::send(&mut session, &apply).await?);
        assert_eq!(panel.feedback, Some("That slot is occupied"));
        assert_eq!(panel.window, Some(window));
        let row: (i16, i16, String) = sqlx::query_as("SELECT slot,tier,imbuement_key FROM game_item_imbuements")
            .fetch_one(&h.pool).await?;
        assert_eq!(row, (0, 1, "oteryn:imbuement.strike".into()));
        assert_eq!(support::count(h, "SELECT count(*) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i53769' AND lifecycle=1").await?, 0);
        Ok(())
    }).await
}
