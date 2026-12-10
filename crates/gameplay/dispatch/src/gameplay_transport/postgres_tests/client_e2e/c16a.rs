use super::super::{TestResult, client_e2e_runtime as support};
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::world_interaction::Target;
use oteryn_session::{ActorPosition, StepDirection, StepDisposition};
use std::num::NonZeroU32;

#[test]
fn client_e2e_c16a_wall_is_visible_and_blocks_movement() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::run_async(async |admin| {
        super::barrier_case(
            admin,
            3180,
            Some((2128, true, 16_000..=24_000)),
            super::BarrierCheck::Client,
        )
        .await?;
        eprintln!("POSTGRES_CASE_COMPLETED client_e2e_c16a_wall_is_visible_and_blocks_movement");
        Ok(())
    })
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
    rune: NonZeroU32,
    wall: u32,
    start: MovementLocalPosition,
) -> TestResult {
    support::play(owner, admitted, async move |mut client| {
        let own = ActorPosition {
            x: start.x,
            y: start.y,
            floor: start.floor,
        };
        let tile = ActorPosition {
            x: own.x + 1,
            ..own
        };
        let rune_item = |client: &oteryn_session::Session<_>| {
            client
                .inventory()?
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == rune)
                .copied()
        };
        let source = rune_item(&client).ok_or("wall rune")?;
        assert_eq!(source.count.get(), 3);
        assert_eq!(
            support::use_rune(&mut client, source.handle, Target::Position(own), own, true).await?,
            "Use with: illegal target or blocked line of sight"
        );
        assert_eq!(rune_item(&client), Some(source));
        assert_eq!(
            support::use_rune(
                &mut client,
                source.handle,
                Target::Position(tile),
                tile,
                true
            )
            .await?,
            "Use with: completed"
        );
        support::wait_for(&mut client, |client| {
            rune_item(client).is_some_and(|item| item.count.get() == 2)
                && client.world_map_snapshot().is_some_and(|view| {
                    view.tiles.iter().any(|view| {
                        view.position == tile
                            && view
                                .items
                                .iter()
                                .any(|item| u32::from(item.appearance_id) == wall)
                    })
                })
        })
        .await?;
        let before = client.world_spatial().actor_position;
        assert_eq!(
            client.step(StepDirection::East).await?.disposition,
            StepDisposition::Blocked
        );
        assert_eq!(client.world_spatial().actor_position, before);
        Ok(())
    })
    .await
}
