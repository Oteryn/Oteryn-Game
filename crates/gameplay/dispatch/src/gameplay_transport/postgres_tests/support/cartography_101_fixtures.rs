//! Rotem Valos, the carried-map USEs, and the guild report run through dispatch.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_protocol_oteryn::{MessageType, item_view, world_object as wire};

pub(super) const NAME: &str = "qengine-rewards-cartography-101";
pub(super) const START: Position = Position {
    x: 32952,
    y: 32685,
    floor: -7,
};

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{ExpectedTile, NativeCrop, native_scene};
    let crop = |bytes, region, bounds, start, site, ids| NativeCrop {
        bytes,
        region,
        bounds,
        start,
        expected: vec![ExpectedTile {
            position: site,
            ids,
            counted_entry: None,
        }],
    };
    native_scene(
        native,
        vec![
            crop(
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z07-x128-y127.b3"
                )
                .as_slice(),
                (7, 128, 127),
                (32951, 32684, 32954, 32687),
                (START.x, START.y),
                (32953, 32685),
                vec![923],
            ),
            crop(
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z09-x129-y125.b3"
                )
                .as_slice(),
                (9, 129, 125),
                (33224, 32010, 33228, 32014),
                (33226, 32012),
                (33226, 32012),
                vec![10113, 310, 5661],
            ),
            crop(
                include_bytes!(
                    "../../../../../../../content/world/placements/region-z11-x128-y123.b3"
                )
                .as_slice(),
                (11, 128, 123),
                (32997, 31610, 33000, 31612),
                (32998, 31611),
                (32999, 31611),
                vec![600],
            ),
        ],
        &[],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let [npc] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.rotem_valos"])
            .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, true)
        .await;
    for (command, word) in [
        (90001, "hi"),
        (90002, "map"),
        (90003, "yes"),
        (90004, "map"),
        (90005, "yes"),
    ] {
        super::qengine_rewards_fixtures::talk_outcome(owner, admitted, npc, command, word).await?;
    }
    let receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key='oteryn:quest-reward/cartography-101/issue'",
    )
    .fetch_one(&h.pool)
    .await?;
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native gameplay")?;
    if !crate::gameplay_transport::npc_command::reward_callbacks::cartography_map_admitted(native) {
        assert_eq!(
            receipts, 0,
            "the NPC must withhold an unmintable survey map"
        );
        let tracks: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/cartography-101/survey'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(tracks, 0, "the survey must remain out of the journal");
        return Ok(());
    }
    assert_eq!(receipts, 1);
    let definition = owner
        .active_generation
        .and_then(|a| a.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i22107", "definition-r1"))
        .ok_or("native survey map")?;
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let capabilities = crate::gameplay_transport::capabilities::SelectedCapabilities::select(
        crate::gameplay_transport::capabilities::PRODUCTION_OFFERED_CAPABILITIES,
        &[
            3,
            oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
            item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
            wire::CAPABILITY_ITEM_USE_V1,
            oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
            wire::CAPABILITY_WORLD_INTERACTION_V1,
        ],
    )
    .ok_or("survey capabilities")?;
    let original = std::mem::replace(&mut admitted.continuity.selected_capabilities, capabilities);
    for (site, from) in [
        (
            Position {
                x: 32953,
                y: 32685,
                floor: -7,
            },
            START,
        ),
        (
            Position {
                x: 33226,
                y: 32012,
                floor: -9,
            },
            Position {
                x: 33226,
                y: 32012,
                floor: -9,
            },
        ),
        (
            Position {
                x: 32999,
                y: 31611,
                floor: -11,
            },
            Position {
                x: 32998,
                y: 31611,
                floor: -11,
            },
        ),
    ] {
        super::l6_native_signs_fixtures::relocate(owner, actor, session, from).await?;
        let map = owner.bundle_map().ok_or("native map")?;
        let key = oteryn_world_bundle::bundle::placement_key(site.floor, site.x, site.y, 0)
            .ok_or("landmark placement")?;
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        let target = wire::WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        };
        let command = admitted.continuity.next_command_id;
        let (_, reply, _, _) = super::guild_wire_fixtures::exchange_capture(
            owner,
            admitted,
            command,
            wire::COMMAND_TYPE_USE_INTENT,
            |initial| {
                let mut handle = None;
                for bytes in initial {
                    let frame =
                        oteryn_protocol_oteryn::decode_wire_envelope(bytes).map_err(debug)?;
                    if frame.message_type() != MessageType::SnapshotChunk {
                        continue;
                    }
                    let (_, domains) =
                        oteryn_protocol_oteryn::decode_snapshot_chunk(frame.payload())
                            .map_err(debug)?;
                    for domain in domains {
                        if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            let view = item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                            handle = view
                                .entries
                                .iter()
                                .find(|item| item.item_definition_ref == definition)
                                .map(|item| item.handle)
                                .or(handle);
                        }
                    }
                }
                wire::encode_item_use_intent(&wire::UseIntent {
                    target: wire::UseTarget::Item(handle.ok_or("carried map handle")?),
                    use_with: None,
                    use_with_position: None,
                    use_with_map_item: Some(wire::MapUseTarget::Object(target)),
                })
                .map_err(|error| format!("{error:?}").into())
            },
            false,
            &mut Vec::new(),
        )
        .await?;
        assert_eq!(
            wire::decode_use_result(&reply).map_err(debug)?,
            wire::UseDisposition::Committed
        );
    }
    admitted.continuity.selected_capabilities = original;
    super::l6_native_signs_fixtures::relocate(owner, actor, session, START).await?;
    super::qengine_rewards_fixtures::talk_outcome(owner, admitted, npc, 90100, "hi").await?;
    super::qengine_rewards_fixtures::talk_outcome(owner, admitted, npc, 90101, "map").await?;
    let maps: i64 = sqlx::query_scalar(
        "SELECT coalesce(sum(quantity), 0)::bigint FROM game_item_instances WHERE definition_production_key = 'oteryn:item.tibia.i22107' AND lifecycle = 1",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(maps, 1);
    let completed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_quest_states WHERE quest_key='oteryn:quest.authored.cartography_101_quest' AND completed_character_revision IS NOT NULL)",
    )
    .fetch_one(&h.pool)
    .await?;
    assert!(completed);
    let achievement: i64 = sqlx::query_scalar(
        "SELECT progress FROM game_character_achievement_progress WHERE achievement_key='oteryn:achievement/cartography_101'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievement, 1);
    Ok(())
}
