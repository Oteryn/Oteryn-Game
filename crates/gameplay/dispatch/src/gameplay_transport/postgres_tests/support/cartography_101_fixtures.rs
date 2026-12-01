use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_gameplay_quests::quest::world_callbacks::{self, NativeSelector, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use std::collections::BTreeMap;

pub(super) const NAME: &str = "qengine-rewards-cartography-101";
const QUEST: &str = "oteryn:quest.authored.cartography_101_quest";
const COUNT: &str = "oteryn:quest-progress/cartography-101/surveyed";
const ASSIGNMENT: &str = "oteryn:quest-progress/cartography-101/assignment";

fn landmarks() -> TestResult<Vec<NativeSelector>> {
    world_callbacks::load()?
        .into_iter()
        .filter(|c| c.quest == QUEST)
        .map(|c| {
            c.selector
                .native
                .ok_or_else(|| "missing native landmark".into())
        })
        .collect()
}

pub(super) fn start() -> TestResult<Position> {
    let at = landmarks()?.first().ok_or("first landmark")?.position;
    Ok(Position { x: at.x + 5, ..at })
}

pub(super) fn world() -> TestResult<crate::map::boot::BundleWorld> {
    use oteryn_world_bundle::{bundle, sector};
    let origin = start()?;
    let (bytes, mut pins) = crate::map::boot::tests::bundle();
    let mut data = bundle::read(&bytes)?;
    data.manifest.palette.truncate(1);
    let mut cells = BTreeMap::from([
        (origin, 0),
        (
            Position {
                y: origin.y + 1,
                ..origin
            },
            0,
        ),
    ]);
    let mut palette = BTreeMap::new();
    for landmark in landmarks()? {
        assert_eq!(landmark.ordinal, 0);
        let next = u32::try_from(data.manifest.palette.len())?;
        let entry = palette.entry(landmark.appearance).or_insert(next);
        if *entry == next {
            data.manifest.palette.push(bundle::PaletteEntry {
                key: format!("oteryn:terrain.tibia.i{}", landmark.appearance),
                family: bundle::Family::Terrain,
                id: next,
                terrain: Some(bundle::Terrain {
                    kind: bundle::TerrainKind::Common,
                    walkable: Some(true),
                    ground_speed: None,
                    blocks_projectile: None,
                }),
            });
        }
        cells.insert(landmark.position, *entry);
    }
    let mut extent = bundle::Extent {
        min_x: origin.x,
        min_y: origin.y,
        max_x: origin.x + 1,
        max_y: origin.y + 1,
        floors: vec![],
    };
    let mut sectors: BTreeMap<_, Vec<_>> = BTreeMap::new();
    for (at, palette) in cells {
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
                flags: 0,
                house: 0,
                zones: vec![],
                items: vec![sector::Item {
                    palette,
                    depth: 0,
                    attrs: Default::default(),
                }],
            });
    }
    extent.floors.sort_unstable();
    extent.floors.dedup();
    data.manifest.world = extent;
    let mut sectors: Vec<_> = sectors
        .into_iter()
        .map(|((floor, sx, sy), mut tiles)| {
            tiles.sort_by_key(|t| (t.y, t.x));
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
    let _ = talk_outcome(owner, admitted, rotem, command + 2, "report").await?;
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(1));
    admitted.continuity.next_command_id = command + 4;
    let sites = landmarks()?;
    for (index, site) in sites.iter().enumerate() {
        travel(owner, admitted, site.position).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        use_native(owner, admitted, 22107, UseDisposition::Committed).await?;
        assert_eq!(stage(h, COUNT).await?, Some(i64::try_from(index + 1)?));
        if index == 0 {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("clock")?;
            use_native(owner, admitted, 22107, UseDisposition::Rejected).await?;
            assert_eq!(stage(h, COUNT).await?, Some(1));
        }
    }
    assert_eq!(carried(h, 22107).await?, 1);
    let reads: i64 = sqlx::query_scalar("SELECT count(*) FROM game_quest_world_tool_reads")
        .fetch_one(&h.pool)
        .await?;
    assert_eq!(reads, i64::try_from(sites.len())?);
    travel(owner, admitted, start()?).await?;
    let command = admitted.continuity.next_command_id;
    let _ = talk_outcome(owner, admitted, rotem, command, "hi").await?;
    let _ = talk_outcome(owner, admitted, rotem, command + 1, "map").await?;
    let _ = talk_outcome(owner, admitted, rotem, command + 2, "report").await?;
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(2));
    let achievements: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/cartography_101'",
    ).fetch_one(&h.pool).await?;
    assert_eq!(achievements, 1);
    Ok(())
}
