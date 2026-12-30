use super::fixture::{Harness, debug};
pub(super) use super::quest_callbacks_fixtures::wait_for_world_action;
use oteryn_gameplay_world::map::view::MapFacts;

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::{
    self,
    world_callbacks::{Callback, Position},
};

use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

#[path = "m44_source_lifecycle/tasks.rs"]
mod tasks;
#[path = "m44_source_lifecycle/uneasy_route.rs"]
mod uneasy_route;

pub(super) const AT: Position = Position {
    x: 33155,
    y: 31297,
    floor: -3,
};

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    curos: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{
        ExpectedTile, NativeCrop, native_scene_with_appearances,
    };
    let mut crops = vec![NativeCrop {
        bytes: include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/world/placements/region-z03-x129-y122.b3"
        )),
        region: (3, 129, 122),
        bounds: (33153, 31295, 33157, 31299),
        start: (33155, 31298),
        expected: vec![ExpectedTile {
            position: (33155, 31297),
            ids: vec![9929, 10052, 10186, 1897],
            counted_entry: None,
        }],
    }];
    if curos {
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x130-y122.b3"
            )),
            region: (7, 130, 122),
            bounds: (33296, 31386, 33300, 31390),
            start: (33155, 31298),
            expected: vec![ExpectedTile {
                position: (33298, 31388),
                ids: vec![9707, 1004, 9996],
                counted_entry: None,
            }],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x129-y122.b3"
            )),
            region: (7, 129, 122),
            bounds: (33137, 31274, 33141, 31278),
            start: (33155, 31298),
            expected: vec![ExpectedTile {
                position: (33139, 31276),
                ids: vec![231],
                counted_entry: None,
            }],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z05-x129-y122.b3"
            )),
            region: (5, 129, 122),
            bounds: (33029, 31273, 33033, 31277),
            start: (33155, 31298),
            expected: vec![],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x129-y122.b3"
            )),
            region: (7, 129, 122),
            bounds: (33173, 31303, 33177, 31307),
            start: (33155, 31298),
            expected: vec![],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z06-x129-y122.b3"
            )),
            region: (6, 129, 122),
            bounds: (33172, 31303, 33176, 31307),
            start: (33155, 31298),
            expected: vec![],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z05-x129-y122.b3"
            )),
            region: (5, 129, 122),
            bounds: (33171, 31303, 33175, 31307),
            start: (33155, 31298),
            expected: vec![],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z10-x129-y122.b3"
            )),
            region: (10, 129, 122),
            bounds: (33156, 31300, 33160, 31304),
            start: (33155, 31298),
            expected: vec![],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z09-x129-y122.b3"
            )),
            region: (9, 129, 122),
            bounds: (33156, 31299, 33160, 31303),
            start: (33155, 31298),
            expected: vec![],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x129-y122.b3"
            )),
            region: (7, 129, 122),
            bounds: (33045, 31293, 33061, 31301),
            start: (33155, 31298),
            expected: vec![ExpectedTile {
                position: (33047, 31295),
                ids: vec![7063, 6258],
                counted_entry: None,
            }],
        });
    }
    let appearances: &[u16] = if curos {
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x130-y122.b3"
            )),
            region: (7, 130, 122),
            bounds: (33296, 31386, 33300, 31390),
            start: (33155, 31298),
            expected: vec![ExpectedTile {
                position: (33298, 31388),
                ids: vec![9707, 1004, 9996],
                counted_entry: None,
            }],
        });
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x129-y122.b3"
            )),
            region: (7, 129, 122),
            bounds: (33137, 31274, 33141, 31278),
            start: (33155, 31298),
            expected: vec![ExpectedTile {
                position: (33139, 31276),
                ids: vec![231],
                counted_entry: None,
            }],
        });
        &[10187, 6259, 3145, 3146]
    } else {
        &[10187]
    };
    native_scene_with_appearances(native, crops, &[], appearances)
}

/// Arrange only the NPC prerequisite; keep the production transition unchanged.
pub(super) fn catalogue(
    original: &quest::QuestStateCatalogue,
    callback: &Callback,
) -> TestResult<quest::QuestStateCatalogue> {
    let tracks = callback
        .storage
        .iter()
        .map(|state| {
            let mut track = original
                .track(&state.track)
                .cloned()
                .ok_or("source track")?;
            track.initial = state.minimum;
            Ok(track)
        })
        .collect::<Result<Vec<_>, &str>>()?;
    quest::QuestStateCatalogue::new(
        original.content_revision(),
        tracks,
        vec![
            original
                .transition(&callback.key)
                .ok_or("source transition")?
                .clone(),
        ],
    )
    .map_err(debug)
}

/// Both source projection shapes must start their complete lifetime after SQL commits.
pub(super) async fn commit_through_barrier(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    use_payload: Vec<u8>,
    delay_us: u64,
    lock_key: i64,
) -> TestResult<(Vec<u8>, u64)> {
    // A real PostgreSQL lock barrier, released only once the writer reaches it.
    // No sleep or injected dispatch result substitutes for the durable path.
    let mut blocker = h.pool.begin().await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(lock_key)
        .execute(&mut *blocker)
        .await?;
    sqlx::query(sqlx::AssertSqlSafe(format!("CREATE FUNCTION m44_commit_barrier() RETURNS trigger LANGUAGE plpgsql AS $$ BEGIN PERFORM pg_advisory_xact_lock({lock_key}); RETURN NEW; END $$")))
        .execute(&h.pool).await?;
    sqlx::query("CREATE TRIGGER m44_commit_barrier BEFORE INSERT ON game_character_quest_receipts FOR EACH ROW EXECUTE FUNCTION m44_commit_barrier()")
        .execute(&h.pool).await?;
    owner
        .states
        .test_owner_time
        .store(5_000_001, std::sync::atomic::Ordering::Relaxed);
    let release = async {
        let limit = std::time::Instant::now() + std::time::Duration::from_secs(30);
        loop {
            let waiting: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM pg_locks WHERE locktype='advisory' AND objid::bigint=$1 AND NOT granted)")
                .bind(lock_key).fetch_one(&h.pool).await?;
            if waiting {
                break;
            }
            if std::time::Instant::now() >= limit {
                return Err("source never reached commit barrier".into());
            }
            tokio::task::yield_now().await;
        }
        owner
            .states
            .test_owner_time
            .store(6_000_001, std::sync::atomic::Ordering::Relaxed);
        let released_at = owner.owner_now().get();
        blocker.rollback().await?;
        Ok::<_, Box<dyn std::error::Error>>(released_at)
    };
    let (result, released_at) = tokio::join!(
        super::quest_world_callbacks_fixtures::wire(owner, admitted, 1, 2, use_payload),
        release
    );
    let released_at = released_at?;
    let result = result?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    let due = owner
        .bundle_map()
        .ok_or("map")?
        .facts
        .next_movement_decay_time()
        .ok_or("source reset timer")?;
    assert_eq!(
        due,
        released_at + delay_us,
        "the full source lifetime starts after durable commit"
    );
    Ok((result, due))
}

pub(super) async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let key =
        oteryn_world_bundle::bundle::placement_key(AT.floor, AT.x, AT.y, 2).ok_or("source key")?;
    let map = owner.bundle_map().ok_or("map")?;
    let payload = |revision| -> TestResult<Vec<u8>> {
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        oteryn_protocol_oteryn::world_object::encode_use_intent(&WorldObjectTarget {
            placement,
            expected_revision: revision,
        })
        .map_err(debug)
    };
    let _clock = owner.freeze_owner_clock_for_test();
    let use_payload = payload(0)?;
    let (result, due) = commit_through_barrier(
        owner,
        admitted,
        h,
        use_payload.clone(),
        10_000_000,
        4_444_001,
    )
    .await?;
    assert_eq!(map.facts.object_revision(key), 1);
    let replay =
        super::quest_world_callbacks_fixtures::wire(owner, admitted, 1, 2, use_payload).await?;
    assert_eq!(result, replay);
    assert_eq!(map.facts.next_movement_decay_time(), Some(due));
    owner
        .states
        .test_owner_time
        .store(7_000_001, std::sync::atomic::Ordering::Relaxed);
    wait_for_world_action(owner, admitted).await?;
    let busy =
        super::quest_world_callbacks_fixtures::wire(owner, admitted, 2, 2, payload(1)?).await?;
    assert_eq!(
        oteryn_protocol_oteryn::world_object::decode_use_result(&busy).map_err(debug)?,
        UseDisposition::NothingToUse
    );
    assert_eq!(map.facts.expire_movement_items(due - 1), 0);
    assert_eq!(map.facts.expire_movement_items(due), 1);
    assert_eq!(map.facts.object_revision(key), 2);
    let receipts: i64 = sqlx::query_scalar("SELECT count(*) FROM game_character_quest_receipts")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(receipts, 1);
    let pos = crate::map::overlay::TilePos {
        x: AT.x,
        y: AT.y,
        floor: AT.floor,
    };
    let base = map
        .overlay
        .base()
        .tile(AT.x, AT.y, AT.floor)
        .ok_or("source tile")?;
    let id = *base
        .ids()
        .iter()
        .zip(base.depths())
        .filter(|(_, depth)| **depth == 0)
        .nth(2)
        .ok_or("source ordinal")?
        .0;
    let restored = map.facts.base_entry(pos, 2, id).ok_or("restored source")?;
    assert_eq!(restored.appearance_id, 10186);
    let active = map
        .facts
        .quest_callback_replacement(key, 10187)
        .ok_or("active source")?;
    let timer = crate::map::facts::QuestCallbackProjection::TimedTransform {
        due: due + 10_000_000,
        restore: restored,
    };
    assert!(
        map.facts
            .apply_quest_callback(key, 2, active, &[], &[], false, Some(&timer))
    );
    assert!(
        map.facts
            .apply_quest_callback(key, 3, active, &[], &[], false, None)
    );
    assert_eq!(map.facts.expire_movement_items(due + 10_000_000), 0);
    assert_eq!(map.facts.object_revision(key), 4);
    assert_eq!(
        map.facts
            .base_entry(pos, 2, id)
            .ok_or("newer source")?
            .appearance_id,
        10187
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED M44 native_use commit_barrier replay busy expiry stale_timer"
    );
    Ok(())
}

pub(super) async fn exercise_curos(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
) -> TestResult {
    use super::m39_bone_journey_fixtures::{carried, grant, stage};
    use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
    use super::questpc8_mystery_geometry_fixtures::arrive;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    use crate::map::overlay::TilePos;
    use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

    const QUEST: &str = "oteryn:quest.an_uneasy_alliance_quest";
    const QUESTLINE: &str = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/questline";
    const DOOR: &str = "oteryn:quest-progress/quest/u8_54/an_uneasy_alliance/quest_door";
    const FRONTIER: &str = "oteryn:quest-progress/quest/u8_54/the_new_frontier/mission06";
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([3, 4, 6, 11, 12, 13, 15, 18]);
    selected.sort_unstable();
    selected.dedup();
    let offered = crate::gameplay_transport::appearance_change::offer::offered(
        owner.offered_capabilities(),
        owner.appearance_available(),
    );
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(&offered, &selected)
            .ok_or("Curos capabilities")?;

    let [curos] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.curos"]).await?;
    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-start").await?.0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(stage(h, QUESTLINE).await?, None);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    arrive(
        owner,
        admitted,
        TilePos {
            x: 33058,
            y: 31299,
            floor: -7,
        },
    )
    .await?;
    super::grizzly_npc_fixtures::questpc8_campaign::hunt(
        owner,
        admitted,
        "oteryn:creature.renegade_orc",
        1,
        9801,
    )
    .await?;
    assert_eq!(stage(h, DOOR).await?, None);
    arrive(
        owner,
        admitted,
        TilePos {
            x: 33155,
            y: 31298,
            floor: -3,
        },
    )
    .await?;
    // Completing the settlement alone must never unlock the rebel mission.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(
            "oteryn:quest-progress/quest/u8_54/the_new_frontier/settlement_access".into(),
            1,
        )],
        118,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    for _ in 0..2 {
        assert_eq!(
            grant(owner, admitted, curos, "l2-alliance-start").await?.0,
            NpcIntentDisposition::Rejected
        );
        assert_eq!(stage(h, QUESTLINE).await?, None);
        assert_eq!(stage(h, DOOR).await?, None);
    }
    // Curos's donor requires a completed New Frontier Mission 06 before the
    // alliance begins. Restore that foreign progress in the canonical catalogue.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(FRONTIER.into(), 5)],
        119,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-start").await?.0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(stage(h, QUESTLINE).await?, Some(1));
    assert_eq!(stage(h, DOOR).await?, Some(0));
    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-report-rebel")
            .await?
            .0,
        NpcIntentDisposition::Rejected
    );

    uneasy_route::breach(owner, admitted).await?;
    arrive(
        owner,
        admitted,
        TilePos {
            x: 33046,
            y: 31295,
            floor: -7,
        },
    )
    .await?;
    let door = object_target(
        owner,
        TilePos {
            x: 33047,
            y: 31295,
            floor: -7,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &door).await?,
        UseDisposition::Committed
    );

    arrive(
        owner,
        admitted,
        TilePos {
            x: 33058,
            y: 31299,
            floor: -7,
        },
    )
    .await?;
    super::grizzly_npc_fixtures::questpc8_campaign::hunt(
        owner,
        admitted,
        "oteryn:creature.renegade_orc",
        1,
        9802,
    )
    .await?;
    assert_eq!(stage(h, DOOR).await?, Some(1));

    arrive(
        owner,
        admitted,
        TilePos {
            x: 33155,
            y: 31298,
            floor: -3,
        },
    )
    .await?;
    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-report-rebel")
            .await?
            .0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(stage(h, QUESTLINE).await?, Some(2));
    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-tower").await?.0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(stage(h, QUESTLINE).await?, Some(3));
    uneasy_route::ascend(owner, admitted).await?;
    let ball = object_target(
        owner,
        TilePos {
            x: AT.x,
            y: AT.y,
            floor: AT.floor,
        },
        2,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &ball).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h, QUESTLINE).await?, Some(4));

    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-finish").await?.0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(stage(h, QUESTLINE).await?, Some(5));
    assert_eq!(carried(h, 10217).await?, 1);
    assert_eq!(
        grant(owner, admitted, curos, "l2-alliance-finish").await?.0,
        NpcIntentDisposition::Rejected
    );
    assert_eq!(carried(h, 10217).await?, 1);
    let completed: bool = sqlx::query_scalar(
        "SELECT completed_character_revision IS NOT NULL FROM game_character_quest_states WHERE quest_key=$1",
    ).bind(QUEST).fetch_one(&h.pool).await?;
    assert!(completed);
    tasks::exercise(owner, admitted, h, authority, curos).await?;
    Ok(())
}
