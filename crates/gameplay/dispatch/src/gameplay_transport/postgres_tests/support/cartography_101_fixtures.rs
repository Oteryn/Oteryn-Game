//! Cartography 101 journey on a synthetic map holding every survey landmark.
//! Ported from the unmerged q115 branch (8a826f4641) onto the direct survey-tool
//! route: the map is used without a target inside each landmark's survey area.
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::BTreeMap;

pub(super) const NAME: &str = "qengine-rewards-cartography-101";
const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
const COUNT: &str = "oteryn:quest-progress/chosen/cartography-101/surveyed";
const ASSIGNMENT: &str = "oteryn:quest-progress/chosen/cartography-101/assignment";
const ACHIEVEMENT: &str = "oteryn:achievement/cartography_101";

fn landmarks() -> TestResult<Vec<Position>> {
    world_callbacks::load()?
        .into_iter()
        .filter(|c| c.quest == QUEST)
        .map(|c| {
            c.selector
                .position
                .ok_or_else(|| "landmark position".into())
        })
        .collect()
}

pub(super) fn start() -> TestResult<Position> {
    let at = *landmarks()?.first().ok_or("first landmark")?;
    Ok(Position { x: at.x + 2, ..at })
}

/// One walkable Ground at the start and at every landmark; nothing else.
pub(super) fn world() -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector};
    let origin = start()?;
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.truncate(1);
    // Every cell reuses the fixture's own walkable Ground tile.
    let ground = data
        .sectors
        .first()
        .and_then(|sector| sector.tiles.first())
        .ok_or("fixture ground")?
        .clone();
    let mut cells: Vec<Position> = vec![
        origin,
        Position {
            y: origin.y + 1,
            ..origin
        },
    ];
    cells.extend(landmarks()?);
    let mut extent = bundle::Extent {
        min_x: origin.x,
        min_y: origin.y,
        max_x: origin.x + 1,
        max_y: origin.y + 1,
        floors: vec![],
    };
    let mut sectors: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for at in cells {
        extent.min_x = extent.min_x.min(at.x);
        extent.min_y = extent.min_y.min(at.y);
        extent.max_x = extent.max_x.max(at.x + 1);
        extent.max_y = extent.max_y.max(at.y + 1);
        extent.floors.push(at.floor);
        sectors
            .entry((at.floor, at.x / 32, at.y / 32))
            .or_default()
            .push(sector::Tile {
                x: at.x,
                y: at.y,
                ..ground.clone()
            });
    }
    extent.floors.sort_unstable();
    extent.floors.dedup();
    data.manifest.world = extent;
    let mut sectors: Vec<_> = sectors
        .into_iter()
        .map(|((floor, sx, sy), mut tiles)| {
            tiles.sort_by_key(|t| (t.y, t.x));
            tiles.dedup_by_key(|t| (t.y, t.x));
            bundle::Sector {
                floor,
                sx,
                sy,
                tiles,
            }
        })
        .collect();
    sectors.sort_by_key(bundle::order);
    let bytes = oteryn_world_bundle::writer::write(&data.manifest, &sectors, &Default::default())?;
    pins.digest = bundle::read(&bytes)?.digest;
    let base = crate::map::load(&bytes, &pins).map_err(debug)?;
    crate::map::boot::boot(
        &bytes,
        &crate::map::boot::BootPins {
            map_revision: crate::map::overlay::map_revision(&base),
            bundle: pins,
            start: crate::map::overlay::TilePos {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        },
        crate::foundation::WorldId::decode(&id(42)).map_err(debug)?,
        crate::foundation::ChannelId::decode(&id(43)).map_err(debug)?,
        |_| None,
    )
    .map_err(debug)
}

async fn achievements(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(ACHIEVEMENT)
    .fetch_one(&h.pool)
    .await?)
}

async fn completed(h: &Harness) -> TestResult<bool> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(bool_or(completed_character_revision IS NOT NULL), false)
         FROM game_character_quest_states WHERE quest_key=$1",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quests_fixtures::{install, travel};
    use super::m39_bone_journey_fixtures::{carried, stage};
    use super::qengine_rewards_fixtures::talk_outcome;
    use super::qengine_voucher_stories_fixtures::use_native;
    use oteryn_protocol_oteryn::container_tree::CAPABILITY_CONTAINER_TREE_V1;
    use oteryn_protocol_oteryn::item_view::{
        CAPABILITY_ITEM_EQUIP_DROP_V1, CAPABILITY_ITEM_VIEW_MOVE_V1,
    };
    use oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1;
    use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
    use oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1;
    use oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES;

    owner.admit_premium(id(40), admitted.game_session_id);
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[
                CAPABILITY_NPC_SERVICE_V1,
                CAPABILITY_ITEM_USE_V1,
                CAPABILITY_ITEM_VIEW_MOVE_V1,
                CAPABILITY_WORLD_SPATIAL_ENTITIES,
                CAPABILITY_ITEM_EQUIP_DROP_V1,
                CAPABILITY_CONTAINER_TREE_V1,
            ],
        )
        .ok_or("Cartography capabilities")?;
    let [rotem] = install(owner, admitted, ["oteryn:npc.rotem_valos"]).await?;
    let command = admitted.continuity.next_command_id;
    let hi = talk_outcome(owner, admitted, rotem, command, "hi").await?;
    assert_eq!(hi.disposition, NpcIntentDisposition::Ok);
    assert!(
        talk_outcome(owner, admitted, rotem, command + 1, "map")
            .await?
            .inventory_changed
    );
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(1));
    assert_eq!(carried(h, 22107).await?, 1);
    // An unfinished survey neither completes the quest nor grants a second map.
    let early = talk_outcome(owner, admitted, rotem, command + 2, "map").await?;
    assert!(!early.inventory_changed);
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(1));
    assert_eq!(carried(h, 22107).await?, 1);
    assert!(!completed(h).await?);
    admitted.continuity.next_command_id = command + 4;
    let sites = landmarks()?;
    for (index, site) in sites.iter().enumerate() {
        travel(owner, admitted, *site).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        assert_eq!(achievements(h).await?, 0);
        use_native(owner, admitted, 22107, UseDisposition::Committed).await?;
        assert_eq!(stage(h, COUNT).await?, Some(i64::try_from(index + 1)?));
        if index == 0 {
            // A charted landmark is charted once.
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("clock")?;
            use_native(owner, admitted, 22107, UseDisposition::Rejected).await?;
            assert_eq!(stage(h, COUNT).await?, Some(1));
        }
    }
    // TibiaWiki: the achievement comes with the last charted spot.
    assert_eq!(achievements(h).await?, 1);
    assert_eq!(carried(h, 22107).await?, 1);
    travel(owner, admitted, start()?).await?;
    let command = admitted.continuity.next_command_id;
    let _ = talk_outcome(owner, admitted, rotem, command, "hi").await?;
    let _ = talk_outcome(owner, admitted, rotem, command + 1, "map").await?;
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(2));
    assert!(completed(h).await?);
    // The finished survey is not rewarded twice.
    let _ = talk_outcome(owner, admitted, rotem, command + 2, "map").await?;
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(2));
    assert_eq!(achievements(h).await?, 1);
    assert_eq!(carried(h, 22107).await?, 1);
    Ok(())
}
