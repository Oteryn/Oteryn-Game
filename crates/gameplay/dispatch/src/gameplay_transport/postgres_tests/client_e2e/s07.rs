//! The fixed bed offers offline training and a valid skill selection reserves the canonical pair.
use super::super::fixture::{Harness, debug, id};
use super::super::hireling_lifecycle_fixtures::{Case, run_with_client_exercise};
use super::{TestResult, support};
use crate::gameplay_transport::{ComposedFreshAdmission, connection::AdmittedSession};
use oteryn_client_runtime::{
    raw_feature,
    server_modal::Answer,
    world_interaction::{self, Action, Command, Selection, Target, world_object::WorldObjectTarget},
};
use oteryn_client_ui::server_modal as panel;
use oteryn_protocol_oteryn::world_map::MapOrigin;

#[test]
fn bed_modal_rejects_invalid_skill_and_commits_sleep_postgres() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    run_with_client_exercise(
        Case::BedRest,
        admin,
        Some(|h, owner, admitted| Box::pin(exercise(h, owner, admitted))),
    )
}

async fn exercise(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: AdmittedSession,
) -> TestResult {
    // The historical character seed predates native appearance creation.
    let mut seed = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *seed)
        .await?;
    sqlx::query(
        "UPDATE game_character_roots SET sex=1
         WHERE character_id=encode($1,'hex')::uuid AND sex IS NULL",
    )
    .bind(id(41).as_slice())
    .execute(&mut *seed)
    .await?;
    seed.commit().await?;

    support::with_client(
        owner,
        admitted,
        oteryn_protocol_oteryn::CharacterId::decode(&id(41)).map_err(debug)?,
        async |mut client| {
            let map = client.world_map_snapshot().ok_or("House map")?;
            let foot = map
                .tiles
                .iter()
                .find(|tile| {
                    (tile.position.x, tile.position.y, tile.position.floor) == (32311, 32804, 7)
                })
                .ok_or("bed tile")?;
            let MapOrigin::BaseOrdinal {
                ordinal,
                object_revision,
            } = foot.items.get(1).ok_or("bed foot")?.origin
            else {
                return Err("bed placement must be stable".into());
            };
            let key = crate::map::view::placement_key(
                crate::map::overlay::TilePos {
                    x: 32311,
                    y: 32804,
                    floor: -7,
                },
                ordinal,
            )
            .ok_or("bed key")?;
            let mut placement = map.header.bundle_digest.to_vec();
            placement.extend(key.to_be_bytes());
            let bed = Command {
                target: Target::Object(WorldObjectTarget {
                    placement,
                    expected_revision: object_revision,
                }),
                action: Action::BedInteract,
                selection: Some(Selection {
                    position: foot.position,
                    binding: Some((
                        map.header.content_generation,
                        map.header.bundle_digest,
                        map.header.reset_epoch,
                    )),
                }),
            };
            let mut dialog = panel::Panel {
                selected: true,
                ..Default::default()
            };
            // Probe terminal acknowledgement support before using the bed, as the native panel does.
            let query = panel::query(&mut dialog).ok_or("probe dialog")?;
            panel::apply_result(&mut dialog, &raw_feature::send(&mut client, &query).await?);
            assert_eq!(
                world_interaction::send(&mut client, &bed).await?,
                "Bed: choose an offline training skill in the server dialog"
            );
            let query = panel::query(&mut dialog).ok_or("query bed skills")?;
            panel::apply_result(&mut dialog, &raw_feature::send(&mut client, &query).await?);
            let choices = dialog.active.as_ref().ok_or("training dialog")?;
            assert_eq!(choices.title, "Choose a Skill");
            assert_eq!(choices.choices.len(), 6);
            let answer = Answer {
                dialog_id: choices.id,
                button_id: 1,
                choice_id: Some(6),
            };
            let valid = panel::answer(&mut dialog, answer).ok_or("training skill")?;
            let mut invalid = valid.clone();
            invalid.payload = Answer {
                choice_id: Some(99),
                ..answer
            }
            .encode()
            .map_err(debug)?;
            panel::apply_result(
                &mut dialog,
                &raw_feature::send(&mut client, &invalid).await?,
            );
            assert_eq!(
                dialog.feedback,
                Some("The server refused the dialog action; retry or cancel")
            );
            assert_eq!(
                support::count(h, "SELECT count(*) FROM game_house_bed_sleep_receipts").await?,
                0
            );
            let valid = panel::answer(&mut dialog, answer).ok_or("retry training skill")?;
            panel::apply_result(&mut dialog, &raw_feature::send(&mut client, &valid).await?);
            assert!(dialog.logged_out);
            assert!(dialog.active.is_none());
            Ok(())
        },
    )
    .await?;
    let head: (i32, i32, i32) = sqlx::query_as(
        "SELECT bed_x,bed_y,bed_z FROM game_house_bed_sleepers WHERE freed_at IS NULL",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(head, (32310, 32804, 7));
    assert_eq!(
        support::count(h, "SELECT count(*) FROM game_house_bed_sleep_receipts").await?,
        1
    );
    Ok(())
}
