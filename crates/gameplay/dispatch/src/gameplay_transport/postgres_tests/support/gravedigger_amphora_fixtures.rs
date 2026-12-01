use super::fixture::{Harness, debug};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub(super) const NAME: &str = "gravedigger-amphora";
pub(super) const AT: Position = Position {
    x: 32975,
    y: 32421,
    floor: -9,
};

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    callback: &Callback,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_crop};
    let appearance = callback.selector.appearance.ok_or("amphora appearance")?;
    native_crop(
        native,
        NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z09-x128-y126.b3"
            )),
            region: (9, 128, 126),
            bounds: (AT.x - 2, AT.y - 2, AT.x + 2, AT.y + 2),
            start: (AT.x + 1, AT.y),
            expected: vec![ExpectedTile {
                position: (AT.x, AT.y),
                ids: vec![231, 1713, u32::from(appearance)],
                counted_entry: None,
            }],
        },
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    callback: &Callback,
) -> TestResult {
    let map = owner.bundle_map().ok_or("map")?;
    let target = oteryn_world_bundle::bundle::placement_key(AT.floor, AT.x, AT.y, 2)
        .ok_or("amphora placement")?;
    assert!(map.facts.quest_callback_matches(
        target,
        None,
        callback.selector.action,
        callback.selector.appearance
    ));
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&target.to_be_bytes());
    let payload = oteryn_protocol_oteryn::world_object::encode_use_intent(&WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(target),
    })
    .map_err(debug)?;

    let reward = callback.item_reward();
    let heart = &reward.as_ref().ok_or("heart reward")?.item;
    let [active, found] = callback.storage.as_slice() else {
        return Err("amphora storage".into());
    };
    let state = async || -> TestResult<(i64, Option<i64>, i64)> {
        Ok(sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_item_instances WHERE definition_production_key=$1 AND lifecycle=1),
                    (SELECT value FROM game_character_quest_tracks WHERE track_key=$2),
                    (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$3)",
        )
        .bind(heart)
        .bind(&found.track)
        .bind(&callback.key)
        .fetch_one(&h.pool)
        .await?)
    };
    let first = super::quest_world_callbacks_fixtures::wire(owner, admitted, 1, 2, payload.clone()).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&first).map_err(debug)?,
        UseDisposition::Rejected
    );
    assert_eq!(state().await?, (0, None, 0));
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, owner, admitted, &[(active.track.clone(), active.set)], 93,
    )
    .await?;

    let mut won = false;
    for attempt in 1_i64..=768 {
        owner.clock_origin = owner.clock_origin
            .checked_sub(std::time::Duration::from_secs(2)).ok_or("USE pacing")?;
        let command = u64::try_from(attempt)? + 1;
        let result = super::quest_world_callbacks_fixtures::wire(
            owner, admitted, command, 2, payload.clone(),
        ).await?;
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?,
            UseDisposition::Committed
        );
        let outcome = state().await?;
        assert_eq!(outcome.2, attempt);
        assert!(outcome.0 == 0 && outcome.1.is_none() || outcome.0 == 1 && outcome.1 == Some(found.set));
        let replay = super::quest_world_callbacks_fixtures::wire(
            owner, admitted, command, 2, payload.clone(),
        ).await?;
        assert_eq!(replay, result);
        assert_eq!(state().await?, outcome);
        if outcome.0 == 1 {
            won = true;
            owner.clock_origin = owner.clock_origin
                .checked_sub(std::time::Duration::from_secs(2)).ok_or("USE pacing")?;
            let repeat = super::quest_world_callbacks_fixtures::wire(
                owner, admitted, command + 1, 2, payload,
            ).await?;
            assert_eq!(
                oteryn_protocol_oteryn::world_object::decode_use_result(&repeat).map_err(debug)?,
                UseDisposition::Rejected
            );
            assert_eq!(state().await?, outcome);
            break;
        }
    }
    assert!(won, "no heart after 768 admitted searches");
    Ok(())
}
