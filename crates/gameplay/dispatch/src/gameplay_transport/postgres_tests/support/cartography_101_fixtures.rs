//! Run Rotem's assignment, all native survey landmarks, and the report through dispatch.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    fixture::{Harness, debug},
};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;

pub(super) const NAME: &str = "qengine-rewards-cartography-101";
const CARTOGRAPHY_QUEST: &str = "oteryn:quest.authored.cartography_101_quest";

pub(super) fn landmarks() -> TestResult<
    impl Iterator<Item = &'static oteryn_gameplay_quests::quest::world_callbacks::Callback>,
> {
    Ok(
        oteryn_gameplay_quests::quest::world_callbacks::embedded_callbacks()?
            .iter()
            .filter(|callback| callback.quest == CARTOGRAPHY_QUEST),
    )
}

/// These two anchors carry a solid item, and the Desert Scarab Lair has no walkable
/// ground east of it. The player stands north-east, inside the direct-use area.
fn solid_anchor(key: &str) -> bool {
    key.ends_with("/desert-scarab-lair") || key.ends_with("/hive-outpost")
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene};
    macro_rules! region_bytes {
        ($file:literal) => {
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/",
                $file
            ))
        };
    }
    let mut crops = Vec::new();
    for callback in landmarks()? {
        let at = callback.selector.position.ok_or("Cartography anchor")?;
        let region = (u8::try_from(-at.floor)?, at.x / 256, at.y / 256);
        let bytes: &[u8] = match region {
            (6, 129, 127) => region_bytes!("region-z06-x129-y127.b3"),
            (7, 125, 128) => region_bytes!("region-z07-x125-y128.b3"),
            (7, 127, 124) => region_bytes!("region-z07-x127-y124.b3"),
            (7, 127, 127) => region_bytes!("region-z07-x127-y127.b3"),
            (7, 127, 128) => region_bytes!("region-z07-x127-y128.b3"),
            (7, 128, 127) => region_bytes!("region-z07-x128-y127.b3"),
            (7, 128, 128) => region_bytes!("region-z07-x128-y128.b3"),
            (7, 129, 123) => region_bytes!("region-z07-x129-y123.b3"),
            (7, 129, 125) => region_bytes!("region-z07-x129-y125.b3"),
            (7, 129, 127) => region_bytes!("region-z07-x129-y127.b3"),
            (7, 130, 123) => region_bytes!("region-z07-x130-y123.b3"),
            (7, 130, 127) => region_bytes!("region-z07-x130-y127.b3"),
            (8, 130, 124) => region_bytes!("region-z08-x130-y124.b3"),
            (11, 126, 128) => region_bytes!("region-z11-x126-y128.b3"),
            _ => return Err(format!("Cartography fixture lacks region {region:?}").into()),
        };
        crops.push(NativeCrop {
            bytes,
            region,
            bounds: if crops.is_empty() {
                (at.x - 1, at.y - 1, at.x + 2, at.y + 2)
            } else {
                // Upper bounds are exclusive; a solid anchor also needs its north-east tile.
                let beside = u16::from(solid_anchor(&callback.key));
                (at.x, at.y - beside, at.x + 1 + beside, at.y + 1)
            },
            start: (at.x, at.y),
            expected: Vec::new(),
        });
    }
    native_scene(native, crops, &[])
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    start: oteryn_gameplay_quests::quest::world_callbacks::Position,
) -> TestResult {
    use super::m39_bone_journey_fixtures::{carried, stage};
    use super::qengine_rewards_fixtures::talk_outcome;
    use oteryn_protocol_oteryn::{MessageType, item_view, world_object as wire};

    const MAP: u32 = 22107;
    const ASSIGNMENT: &str = "oteryn:quest-progress/cartography-101/assignment";
    const SURVEYED: &str = "oteryn:quest-progress/cartography-101/surveyed";
    let offered = owner.offered_capabilities();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            offered,
            &[
                3,
                oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
                item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
                wire::CAPABILITY_ITEM_USE_V1,
                oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
                wire::CAPABILITY_WORLD_INTERACTION_V1,
                oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
            ],
        )
        .ok_or("Cartography capabilities")?;
    let [rotem] =
        super::classic_quests_fixtures::install(owner, admitted, ["oteryn:npc.rotem_valos"])
            .await?;
    let session = admitted.game_session_id;
    let actor = admitted.runtime_actor.ok_or("Cartography player")?;
    owner.refresh_quest_session(session, true).await;
    assert!(owner.session_premium_gate(session).await.premium_current());

    // Direct NPC calls record no command ingress: keep their ids outside the wire counter.
    let first = 90_000;
    assert_eq!(
        talk_outcome(owner, admitted, rotem, first, "hi")
            .await?
            .disposition,
        NpcIntentDisposition::Ok
    );
    let active = owner.active_generation.take();
    let unavailable = talk_outcome(owner, admitted, rotem, first + 1, "map").await;
    owner.active_generation = active;
    assert!(unavailable?.conversation.is_none());
    assert_eq!(stage(h, ASSIGNMENT).await?, None);
    assert_eq!(carried(h, MAP).await?, 0);

    let offer = talk_outcome(owner, admitted, rotem, first + 2, "map").await?;
    assert!(!offer.inventory_changed);
    assert!(
        offer
            .conversation
            .ok_or("map offer")?
            .lines
            .join(" ")
            .contains("charting the world - interested?")
    );
    assert_eq!(stage(h, ASSIGNMENT).await?, None);
    talk_outcome(owner, admitted, rotem, first + 3, "no").await?;
    assert_eq!(carried(h, MAP).await?, 0);
    talk_outcome(owner, admitted, rotem, first + 4, "map").await?;
    let assignment = talk_outcome(owner, admitted, rotem, first + 5, "yes").await?;
    assert!(
        assignment
            .conversation
            .ok_or("assignment")?
            .lines
            .join(" ")
            .contains("above and below sea level")
    );
    assert!(assignment.inventory_changed);
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(1));
    assert_eq!(carried(h, MAP).await?, 1);
    let replay = talk_outcome(owner, admitted, rotem, first + 5, "yes").await?;
    assert!(!replay.inventory_changed);
    assert_eq!(carried(h, MAP).await?, 1);
    let list = talk_outcome(owner, admitted, rotem, first + 6, "list").await?;
    assert!(
        list.conversation
            .ok_or("landmarks")?
            .lines
            .join(" ")
            .contains("iceberg")
    );
    let progress = talk_outcome(owner, admitted, rotem, first + 7, "map").await?;
    assert!(!progress.inventory_changed);
    let reminder = talk_outcome(owner, admitted, rotem, first + 8, "yes").await?;
    assert!(
        reminder
            .conversation
            .ok_or("survey reminder")?
            .lines
            .join(" ")
            .contains("How is it going?")
    );
    talk_outcome(owner, admitted, rotem, first + 9, "report").await?;
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(1));

    let index = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("Cartography item index")?;
    let definition = index
        .definition_ref("Item", "oteryn:item.tibia.i22107", "definition-r1")
        .ok_or("survey map definition")?;
    // The hive outpost landmark opens only after the outpost Mini World Change.
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions(
        h,
        owner,
        admitted,
        &[(ASSIGNMENT.into(), 1)],
        &["oteryn:quest.authored.hive_outpost_mini_world_change".into()],
        152,
    )
    .await?;
    owner.refresh_quest_session(session, false).await;
    let landmarks = landmarks()?;
    let mut surveyed = 0;
    for landmark in landmarks {
        let mut at = landmark.selector.position.ok_or("Cartography anchor")?;
        if solid_anchor(&landmark.key) {
            at.x += 1;
            at.y -= 1;
        }
        super::l6_native_signs_fixtures::relocate(owner, actor, session, at).await?;
        for replay in [false, true] {
            owner.clock_origin = owner
                .clock_origin
                .checked_sub(std::time::Duration::from_secs(2))
                .ok_or("owner clock")?;
            let command = admitted.continuity.next_command_id;
            let (_, reply, _, _) = super::guild_wire_fixtures::exchange_capture(
                owner,
                admitted,
                command,
                wire::COMMAND_TYPE_USE_INTENT,
                |initial| {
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
                            if domain.domain_id != item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                                continue;
                            }
                            let view = item_view::decode_character_inventory(domain.payload)
                                .map_err(debug)?;
                            if let Some(map) = view
                                .entries
                                .iter()
                                .find(|entry| entry.item_definition_ref == definition)
                            {
                                return wire::encode_item_use_intent(&wire::UseIntent {
                                    target: wire::UseTarget::Item(map.handle),
                                    use_with: None,
                                    use_with_position: None,
                                    use_with_map_item: None,
                                })
                                .map_err(debug);
                            }
                        }
                    }
                    Err("carried survey map handle".into())
                },
                false,
                &mut Vec::new(),
            )
            .await?;
            let disposition = wire::decode_use_result(&reply).map_err(debug)?;
            if !replay {
                assert_eq!(disposition, wire::UseDisposition::Committed);
                surveyed += 1;
            }
            assert_eq!(stage(h, SURVEYED).await?, Some(surveyed));
        }
    }

    super::l6_native_signs_fixtures::relocate(owner, actor, session, start).await?;
    talk_outcome(owner, admitted, rotem, first + 10, "hi").await?;
    talk_outcome(owner, admitted, rotem, first + 11, "report").await?;
    talk_outcome(owner, admitted, rotem, first + 12, "report").await?;
    assert_eq!(stage(h, ASSIGNMENT).await?, Some(2));
    assert_eq!(carried(h, MAP).await?, 1);
    // The report grants the achievement at once; no counted progress row exists.
    let achievement: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key='oteryn:achievement/cartography_101'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(achievement, 1);
    let completed: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_quest_states WHERE quest_key=$1 AND completed_character_revision IS NOT NULL)",
    )
    .bind(CARTOGRAPHY_QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert!(completed);
    let description = super::quest_world_callbacks_fixtures::native_journal_description(
        owner,
        *admitted,
        "Cartography 101 Quest",
        "Guild survey",
        true,
    )
    .await?;
    assert!(
        description.contains("accepted your completed survey"),
        "{description}"
    );
    Ok(())
}
