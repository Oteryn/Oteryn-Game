use super::super::fixture::Harness;
use super::TestResult;
use super::support::{
    self, Case, carried_handle, count, count_for_item, item_ref, play_selected, runtime,
    use_on_carried,
};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use runtime::world_interaction::{Action, Command, Target, send};

use super::super::client_e2e_combat_wait as combat_wait;

#[test]
fn client_e2e_i12_pick_refines_one_stone_and_refuses_wrong_tool() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    support::scenario(Case::I12)
}

pub(super) async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    let pick = "oteryn:item.tibia.i3456";
    let stone = "oteryn:item.tibia.i10310";
    let shovel = "oteryn:item.tibia.i3457";
    super::super::item_forge_fixtures::support::seed_items(
        h,
        &[(90, pick, 1, 0), (91, stone, 2, 0), (92, shovel, 1, 0)],
    )
    .await?;
    let pick = item_ref(owner, pick)?;
    let stone = item_ref(owner, stone)?;
    let shovel = item_ref(owner, shovel)?;
    play_selected(owner, admitted, async |mut client| {
        let tool = carried_handle(&client, pick)?;
        let target = carried_handle(&client, stone)?;
        let before = client.inventory().ok_or("mining tools and shiny stones")?.clone();
        carried_handle(&client, shovel)?;
        // A carried shovel reaches the mining owner's wrong-tool check.
        let wrong_tool = Command {
            target: Target::Item(target),
            action: Action::UseDefinitionOn(shovel),
            selection: None,
        };
        assert_eq!(send(&mut client, &wrong_tool).await?, "Use with: nothing to use here");
        assert_eq!(client.inventory(), Some(&before));
        assert_eq!(count(h, "SELECT count(*) FROM game_pick_refinements").await?, 0);

        assert_eq!(use_on_carried(&mut client, tool, target).await?, "Use with: completed");
        combat_wait::for_client_state(&mut client, "one shiny stone remaining", |client| {
            client.inventory().is_some_and(|inventory| inventory.entries.iter().any(|item| item.item_definition_ref == stone && item.count.get() == 1))
        }).await?;
        let reward: String = sqlx::query_scalar("SELECT u.flask_definition_production_key FROM game_pick_refinements p JOIN game_item_use_records u USING(transaction_id)")
            .fetch_one(&h.pool).await?;
        let definition = item_ref(owner, &reward)?;
        let quantity = |inventory: &oteryn_session::CharacterInventory| inventory.entries.iter().filter(|item| item.item_definition_ref == definition).map(|item| item.count.get()).sum::<u32>();
        assert_eq!(quantity(client.inventory().ok_or("refined backpack")?), quantity(&before) + 1);
        assert_eq!(carried_handle(&client, pick)?, tool);
        assert_eq!(count_for_item(h, "SELECT quantity FROM game_item_instances WHERE item_instance_id=encode($1,'hex')::uuid AND lifecycle=1", 91).await?, 1);
        assert_eq!(count_for_item(h, "SELECT count(*) FROM game_pick_refinements WHERE tool_item_instance_id=encode($1,'hex')::uuid", 90).await?, 1);
        Ok(())
    }).await
}
