use super::super::{
    TestResult, client_e2e_combat_wait as combat_wait, client_e2e_runtime as support,
};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::world_interaction::Target;
use oteryn_session::{ActorPosition, StepDirection, StepDisposition};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c07_fire_field_appears_and_protection_zone_refuses() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::large_stack(|| {
        super::run(async |admin| {
            for protected in [false, true] {
                super::field_scenario(
                    admin.clone(),
                    3188,
                    1,
                    21465,
                    true,
                    protected,
                    false,
                    super::Scenario::ClientFire,
                )
                .await?;
            }
            eprintln!(
                "POSTGRES_CASE_COMPLETED client_e2e_c07_fire_field_appears_and_protection_zone_refuses"
            );
            Ok(())
        })
    })
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    definition: NonZeroU32,
    start: MovementLocalPosition,
    output: u32,
    committed: bool,
) -> TestResult {
    support::play_selected(owner, admitted, async move |mut client| {
        let tile = ActorPosition {
            x: start.x + 1,
            y: start.y,
            floor: start.floor,
        };
        let has_field = |client: &oteryn_session::Session<_>| {
            client.world_map_snapshot().is_some_and(|view| {
                view.tiles.iter().any(|view| {
                    view.position == tile
                        && view
                            .items
                            .iter()
                            .any(|item| u32::from(item.appearance_id) == output)
                })
            })
        };
        let rune = |client: &oteryn_session::Session<_>| {
            client
                .inventory()?
                .entries
                .iter()
                .find(|item| item.item_definition_ref == definition)
                .copied()
        };
        assert!(!has_field(&client));
        let source = rune(&client).ok_or("Fire Field rune")?;
        // Bundle map tiles already carry the Global floor used by the rune intent.
        let text = support::use_rune(
            &mut client,
            source.handle,
            Target::Position(tile),
            tile,
            false,
        )
        .await?;
        if committed {
            assert_eq!(text, "Use with: completed");
            combat_wait::for_client_state(&mut client, "Fire Field and rune debit", |client| {
                has_field(client)
                    && rune(client).is_some_and(|item| item.count.get() + 1 == source.count.get())
            })
            .await?;
            let before = client.world_spatial().actor_position;
            assert_eq!(
                client.step(StepDirection::East).await?.disposition,
                StepDisposition::Moved
            );
            let after = client.world_spatial().actor_position;
            assert_eq!(after.x, before.x + 1);
            assert_eq!((after.y, after.floor), (before.y, before.floor));
        } else {
            assert_eq!(text, "Use with: illegal target or blocked line of sight");
            assert_eq!(rune(&client), Some(source));
            assert!(!has_field(&client));
        }
        Ok(())
    })
    .await
}
