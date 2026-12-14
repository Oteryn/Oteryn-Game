//! A personal cauldron survey never credits brewing, combat or a global event.
use super::koshei::step;
use super::*;
use oteryn_protocol_oteryn::world_spatial::StepDirection;

pub(in super::super) const QUEST: &str = "oteryn:quest.authored.bewitched";
pub(in super::super) const TRACK: &str = "oteryn:quest-progress/authored/bewitched/s1";



pub(in super::super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_crop};
    native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z12-x127-y124.b3"
            )),
            region: (12, 127, 124),
            bounds: (32729, 31932, 32735, 31937),
            start: (32734, 31935),
            expected: vec![
                ExpectedTile {
                    position: (32732, 31935),
                    ids: vec![7272, 12023],
                    counted_entry: None,
                },
                ExpectedTile {
                    position: (32733, 31935),
                    ids: vec![7272],
                    counted_entry: None,
                },
                ExpectedTile {
                    position: (32734, 31935),
                    ids: vec![7272],
                    counted_entry: None,
                },
            ],
        },
    )
}

pub(in super::super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    assert_eq!(later_stage_rows(h).await?, 0);
    let legacy = legacy_states(h).await?;
    assert_eq!(
        legacy, 0,
        "no global cauldron event state is arranged by this survey fixture"
    );
    let premium = owner.premium_coordinator.take();
    let visit = step(owner, admitted, 1, StepDirection::West).await;
    owner.premium_coordinator = premium;
    visit?;
    assert_eq!(
        counts(h).await?,
        (1, 1, 0),
        "the landmark survey needs no Premium/event activation"
    );
    step(owner, admitted, 1, StepDirection::West).await?;
    assert_eq!(counts(h).await?, (1, 1, 0));
    step(owner, admitted, 2, StepDirection::East).await?;
    step(owner, admitted, 3, StepDirection::West).await?;
    assert_eq!(
        counts(h).await?,
        (1, 1, 0),
        "no farming or whole-quest completion"
    );
    assert_eq!(
        legacy_states(h).await?,
        legacy,
        "survey never activates global cauldron events/raids"
    );
    assert_eq!(
        later_stage_rows(h).await?,
        0,
        "survey cannot credit ingredients, brewing, combat or completion"
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "current quest fence")?
        .ok_or("session fence")?
        .item_fence();
    use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
    for (message, item, stage) in [
        (7001, "oteryn:item.tibia.i8031", "s2"),
        (7002, "oteryn:item.tibia.i11982", "s3"),
    ] {
        let offer = Offering {
            position: Position {
                x: 32733,
                y: 31935,
                floor: -12,
            },
            item: item.into(),
            count: 3,
        };
        super::super::quest_world_callbacks_fixtures::input_item(
            owner, fence, &offer, message, true,
        )
        .await?;
        crate::gameplay_transport::quest_collections::after_move(
            owner,
            admitted.runtime_actor.ok_or("runtime actor")?,
            crate::gameplay_transport::connection::UseCommand {
                game_session_id: admitted.game_session_id,
                command_id: message + 10,
                item_fence: Some(fence),
            },
        )
        .await;
        let value: i64 =
            sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
                .bind(format!("oteryn:quest-progress/authored/bewitched/{stage}"))
                .fetch_one(&h.pool)
                .await?;
        assert_eq!(value, 1, "the native inventory owner credits {stage}");
    }
    Ok(())
}

pub(in super::super) async fn later_stage_rows(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT count(*) FROM game_character_quest_tracks WHERE track_key LIKE 'oteryn:quest-progress/authored/bewitched/%' AND track_key <> $1 AND track_key <> $2")
        .bind(TRACK).bind(format!("{TRACK}/visited/entry")).fetch_one(&h.pool).await?)
}

pub(in super::super) async fn legacy_states(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_world_change_states WHERE change_key='bewitched'",
    )
    .fetch_one(&h.pool)
    .await?)
}

pub(in super::super) async fn counts(h: &Harness) -> TestResult<(i64, i64, i64)> {
    Ok(sqlx::query_as("SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key='oteryn:quest-callback/m01b/bewitched/s1/entry'),(SELECT coalesce(max(value),0) FROM game_character_quest_tracks WHERE track_key=$1),(SELECT count(*) FROM game_character_quest_states WHERE quest_key=$2 AND completed_character_revision IS NOT NULL)")
        .bind(TRACK).bind(QUEST).fetch_one(&h.pool).await?)
}
