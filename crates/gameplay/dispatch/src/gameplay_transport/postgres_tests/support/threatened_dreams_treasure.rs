//! Shared sourced sites and native calls for the final Feyrist chapter.
use super::{
    AdmittedSession, ComposedFreshAdmission, TestResult,
    classic_quests_fixtures::{progress, talk, talk_expecting},
    fixture::{Harness, debug},
    l6_native_signs_fixtures::relocate,
    quest_world_callbacks_fixtures::wire,
};
use crate::gameplay_transport::connection::UseCommand;
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget,
    decode_use_result, encode_item_use_intent,
};

pub(super) const STONE_TRACK: &str =
    "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/grumpy_stone";
const TREE_TRACK: &str =
    "oteryn:quest-progress/quest/u11_40/threatened_dreams/mission04/tired_tree";
pub(super) const MOSAIC: Position = Position {
    x: 32363,
    y: 32416,
    floor: -7,
};
pub(super) const MAP_PARTS: [&str; 4] = [
    "oteryn:item.tibia.i24943",
    "oteryn:item.tibia.i24944",
    "oteryn:item.tibia.i24945",
    "oteryn:item.tibia.i24946",
];
pub(super) const COMPLETE_MAP: &str = "oteryn:item.tibia.i24947";
pub(super) const RAKE: &str = "oteryn:item.tibia.i3452";
pub(super) const AGARIC: Position = ground(32319, 31701);
const FAIRY_PRESENT: &str = "oteryn:item.tibia.i25302";
const MILK_TOOTH: &str = "oteryn:item.tibia.i25303";
pub(super) const BEDS: [(Position, &[u16]); 3] = [
    (
        Position {
            x: 32391,
            y: 32220,
            floor: -6,
        },
        &[2487],
    ),
    (
        Position {
            x: 33001,
            y: 32060,
            floor: -5,
        },
        &[17533, 2487],
    ),
    (
        Position {
            x: 32328,
            y: 31794,
            floor: -6,
        },
        &[2487],
    ),
];

// Depth-zero props above the ground in the published World stacks.
pub(super) const STONES: [(Position, &[u16]); 5] = [
    (ground(32617, 31863), &[25448]),
    (ground(32616, 31864), &[4536, 25449]),
    (ground(32615, 31866), &[4535, 25459]),
    (ground(32620, 31864), &[4538, 4536, 25456]),
    (ground(32619, 31865), &[25454]),
];

const fn ground(x: u16, y: u16) -> Position {
    Position { x, y, floor: -7 }
}

const fn west(site: Position) -> Position {
    Position {
        x: site.x - 1,
        ..site
    }
}
pub(super) async fn earn_map_fragments(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    [tree, stone]: [oteryn_protocol_oteryn::world_spatial_entities::EntityRef; 2],
) -> TestResult<(Vec<String>, i64)> {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    assert_eq!(progress(owner, admitted, authority, TREE_TRACK).await?, 0);
    talk(owner, admitted, tree, 2219, "hi").await?;
    let premature = talk(owner, admitted, tree, 2220, "seeds of life").await?;
    assert!(premature.iter().all(|line| !line.contains("take this map part")));
    assert_eq!(progress(owner, admitted, authority, TREE_TRACK).await?, 0);
    assert_eq!(quantity(h, MAP_PARTS[1]).await?, 0, "the story topic was never offered");
    let map_offer = talk(owner, admitted, tree, 2221, "map").await?;
    // data-global/npc/tired_tree.lua:66, the Tired Tree's own words.
    assert!(map_offer.iter().any(|line| line.contains("we are so tired")), "{map_offer:?}");
    assert_eq!(progress(owner, admitted, authority, TREE_TRACK).await?, 0);
    let accepted = talk(owner, admitted, tree, 2222, "yes").await?;
    assert!(accepted.iter().any(|line| line.contains("dryads")), "{accepted:?}");
    let tree_accepted = progress(owner, admitted, authority, TREE_TRACK).await?;
    assert_eq!(tree_accepted, 1);
    talk(owner, admitted, tree, 2223, "mission").await?;
    let ready = talk(owner, admitted, tree, 2224, "yes").await?;
    assert!(ready.iter().any(|line| line.contains("listening")), "{ready:?}");
    talk(owner, admitted, tree, 2225, "the seeds of life").await?;
    assert_eq!(progress(owner, admitted, authority, TREE_TRACK).await?, 2);
    assert_eq!(
        quantity(h, MAP_PARTS[1]).await?,
        1,
        "telling the story awards the second fragment"
    );
    talk(owner, admitted, tree, 2226, "the seeds of life").await?;
    assert_eq!(quantity(h, MAP_PARTS[1]).await?, 1);

    talk(owner, admitted, stone, 2230, "hi").await?;
    let offer = talk(owner, admitted, stone, 2231, "mission").await?;
    assert!(offer.iter().any(|line| line.contains("scratch")), "{offer:?}");
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 0);
    let accepted = talk(owner, admitted, stone, 2232, "yes").await?;
    assert!(accepted.iter().any(|line| line.contains("metal")), "{accepted:?}");
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 1);
    let reminder =
        talk_expecting(owner, admitted, stone, 2233, "mission", NpcIntentDisposition::Ok).await?;
    assert!(
        reminder.iter().any(|line| line.contains("suffering stones yet")),
        "{reminder:?}"
    );
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 1);
    assert_eq!(quantity(h, MAP_PARTS[2]).await?, 0);
    relocate(owner, actor, session, west(AGARIC)).await?;
    assert_ne!(
        use_site(owner, admitted, AGARIC, 2240).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, MAP_PARTS[3]).await?, 0);

    let rake = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", RAKE, "definition-r1"))
        .ok_or("rake definition")?;
    for (site, props) in STONES {
        relocate(owner, actor, session, west(site)).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(rake),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(
                owner,
                site,
                u8::try_from(props.len())?,
            )?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let command_id = admitted.continuity.next_command_id;
        let result = wire(
            owner,
            admitted,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        assert_eq!(
            decode_use_result(&result).map_err(debug)?,
            UseDisposition::Committed,
            "Rake at {site:?}"
        );
    }
    assert_eq!(quantity(h, RAKE).await?, 1);
    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, stone, 2250, "hi").await?;
    talk(owner, admitted, stone, 2251, "mission").await?;
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 2);
    assert_eq!(quantity(h, MAP_PARTS[2]).await?, 1);
    talk_expecting(
        owner,
        admitted,
        stone,
        2252,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, MAP_PARTS[2]).await?, 1);

    relocate(owner, actor, session, west(AGARIC)).await?;
    assert_eq!(
        use_site(owner, admitted, AGARIC, 2260).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(owner, admitted, authority, STONE_TRACK).await?, 3);
    assert_eq!(quantity(h, MAP_PARTS[3]).await?, 1);
    assert_ne!(
        use_site(owner, admitted, AGARIC, 2261).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, MAP_PARTS[3]).await?, 1);
    relocate(owner, actor, session, west(MOSAIC)).await?;
    Ok((map_offer, tree_accepted))
}

pub(super) async fn deliver_tooth_fairy_presents(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    authority: &crate::durability::character_authority::ReconciledCharacterAuthority<'_, '_>,
    h: &Harness,
    tooth_fairy: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    talk(owner, admitted, tooth_fairy, 2270, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        tooth_fairy,
        2271,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, FAIRY_PRESENT).await?, 0);
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, authority, 30).await?;
    talk(owner, admitted, tooth_fairy, 2272, "mission").await?;
    talk(owner, admitted, tooth_fairy, 2273, "yes").await?;
    assert_eq!(
        quantity(h, FAIRY_PRESENT).await?,
        3,
        "the fairy gives three presents"
    );
    talk_expecting(
        owner,
        admitted,
        tooth_fairy,
        2274,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, MAP_PARTS[0]).await?, 0);

    let present = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", FAIRY_PRESENT, "definition-r1"))
        .ok_or("present definition")?;
    // Test a duplicate immediately, while the actor still has other presents.
    for (index, (site, stack)) in [BEDS[0], BEDS[0], BEDS[1], BEDS[2]].into_iter().enumerate() {
        relocate(owner, actor, session, west(site)).await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(present),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(object_target(
                owner,
                site,
                u8::try_from(stack.len())?,
            )?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let command_id = admitted.continuity.next_command_id;
        let output = wire(
            owner,
            admitted,
            command_id,
            COMMAND_TYPE_USE_INTENT,
            payload,
        )
        .await?;
        let disposition = decode_use_result(&output).map_err(debug)?;
        if index == 1 {
            assert_eq!(disposition, UseDisposition::Rejected);
            assert_eq!(quantity(h, FAIRY_PRESENT).await?, 2);
            assert_eq!(quantity(h, MILK_TOOTH).await?, 1);
        } else {
            assert_eq!(disposition, UseDisposition::Committed);
        }
    }
    assert_eq!(quantity(h, FAIRY_PRESENT).await?, 0);
    assert_eq!(quantity(h, MILK_TOOTH).await?, 3);

    relocate(owner, actor, session, west(MOSAIC)).await?;
    talk(owner, admitted, tooth_fairy, 2280, "hi").await?;
    talk(owner, admitted, tooth_fairy, 2281, "mission").await?;
    assert_eq!(quantity(h, MILK_TOOTH).await?, 0);
    assert_eq!(quantity(h, MAP_PARTS[0]).await?, 1);
    talk_expecting(
        owner,
        admitted,
        tooth_fairy,
        2282,
        "mission",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(quantity(h, MAP_PARTS[0]).await?, 1);
    Ok(())
}

pub(super) async fn quantity(h: &Harness, item: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(quantity), 0)::bigint FROM game_item_instances WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(item)
    .fetch_one(&h.pool)
    .await?)
}

pub(super) async fn use_site(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    site: Position,
    command_id: u64,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    Ok(owner
        .use_world_object(
            admitted.runtime_actor.ok_or("actor")?,
            UseCommand {
                game_session_id: admitted.game_session_id,
                command_id,
                item_fence: Some(fence.item_fence()),
            },
            object_target(owner, site, 1)?,
        )
        .await
        .disposition)
}

pub(super) fn object_target(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    site: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    let map = owner.bundle_map().ok_or("fairy treasure map")?;
    let key = oteryn_world_bundle::bundle::placement_key(site.floor, site.x, site.y, ordinal)
        .ok_or("fairy treasure placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}
