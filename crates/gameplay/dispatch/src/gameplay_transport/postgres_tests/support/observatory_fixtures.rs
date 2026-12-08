use super::classic_quests_fixtures::{install_published, talk, travel};
use super::fixture::{Harness, debug};
use super::qengine_outfit_stories_fixtures::seed_quest_prerequisites;
use super::quest_world_callbacks_fixtures::{input_item, native_journal_description_and_resume};
use super::questpc8_authored_programmes_fixtures::{object_target, use_target};
use super::shards_research_fixtures::{enable_native_views, interact_from, quantity};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::quest_tool_use::CELESTIAL_CHART_UTC_MS;
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};

pub(super) const VARIANT: &str = "observatory";
pub(super) const START: Position = at(33729, 32827, -4);
const VRI_SQUARE: Position = at(33780, 32735, -2);
const TARISU: Position = at(33798, 32860, -6);
const UDU: Position = at(33849, 32789, -2);
const DOOR: Position = at(33847, 32785, -4);
const LEVER: Position = at(33843, 32784, -7);
const WHEEL: Position = at(33842, 32787, -7);
const NEST: Position = at(33716, 32777, -2);
const CHART: u32 = 39136;
const QUEST: &str = "oteryn:quest.within_the_tides_quest";
const TRACK: &str = "oteryn:quest-progress/authored/within-the-tides/";
const SITES: [(Position, &str); 3] = [
    (at(33716, 32677, -5), "chart-turtle"),
    (at(33876, 32818, -6), "chart-southern-crab"),
    (at(33747, 32786, -2), "chart-smaller-rose"),
];

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(
        native,
        START,
        &[
            VRI_SQUARE, TARISU, UDU, DOOR, LEVER, NEST, SITES[0].0, SITES[1].0, SITES[2].0,
        ],
    )
}

async fn use_scenery(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    cell: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    let object = object_target(
        owner,
        TilePos {
            x: cell.x,
            y: cell.y,
            floor: cell.floor,
        },
        ordinal,
    )?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &object).await
}

async fn chart(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    hour: u64,
) -> TestResult<UseDisposition> {
    let reference = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i39136", "definition-r1"))
        .ok_or("Udu's celestial chart")?;
    let intent = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let (next, disposition, _) = CELESTIAL_CHART_UTC_MS
        .scope(
            hour * 150_000,
            super::rust_lottery_fixtures::exchange_latest_source(
                owner,
                *admitted,
                command,
                &intent,
                Some(reference),
            ),
        )
        .await?;
    *admitted = next;
    Ok(disposition)
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("observatory quest pin")?;
    seed_quest_prerequisites(h, owner, admitted, &[(format!("{TRACK}story"), 5)], 130).await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?.npcs;
    let [candra, tarisu, vrisaki, udu] = install_published(
        owner,
        admitted,
        [
            "oteryn:npc.candra",
            "oteryn:npc.tarisu",
            "oteryn:npc.vrisaki",
            "oteryn:npc.udu",
        ],
        &npcs,
    )
    .await?;
    for (npc, position, keywords) in [
        (candra, START, &["hi", "mission", "yes"][..]),
        (tarisu, TARISU, &["hi", "mission"]),
        (vrisaki, VRI_SQUARE, &["hi", "mission"]),
        (udu, UDU, &["hi", "mission", "yes"]),
    ] {
        travel(owner, admitted, position).await?;
        for keyword in keywords {
            let command = admitted.continuity.next_command_id;
            talk(owner, admitted, npc, command, keyword).await?;
        }
    }
    let state = |key: &str| {
        sqlx::query_scalar::<_, i64>(
            "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
        )
        .bind(format!("{TRACK}{key}"))
        .fetch_one(&h.pool)
    };
    assert_eq!(state("observatory").await?, 2);
    travel(owner, admitted, at(33847, 32786, -4)).await?;
    assert_eq!(
        use_scenery(owner, admitted, DOOR, 1).await?,
        UseDisposition::Committed
    );
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "observatory hammer fence")?
        .ok_or("observatory hammer fence")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: WHEEL,
            item: "oteryn:item.tibia.i3460".into(),
            count: 1,
        },
        811,
        true,
    )
    .await?;
    let approach = at(33843, 32787, -7);
    assert_eq!(
        interact_from(owner, admitted, 3460, approach, WHEEL, 1).await?,
        UseDisposition::Rejected
    );
    travel(owner, admitted, at(33843, 32785, -7)).await?;
    assert_eq!(
        use_scenery(owner, admitted, LEVER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        interact_from(owner, admitted, 3460, approach, WHEEL, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 3460).await?, 1);
    travel(owner, admitted, UDU).await?;
    for keyword in ["hi", "mission"] {
        let command = admitted.continuity.next_command_id;
        talk(owner, admitted, udu, command, keyword).await?;
    }
    assert_eq!(state("observatory").await?, 5);
    travel(owner, admitted, at(33717, 32777, -2)).await?;
    assert_eq!(
        use_scenery(owner, admitted, NEST, 3).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 39241).await?, 1);
    travel(owner, admitted, UDU).await?;
    for keyword in ["hi", "mission"] {
        let command = admitted.continuity.next_command_id;
        talk(owner, admitted, udu, command, keyword).await?;
    }
    assert_eq!(quantity(h, owner, 39241).await?, 0);
    assert_eq!(quantity(h, owner, CHART).await?, 1);
    assert_eq!(chart(owner, admitted, 20).await?, UseDisposition::Rejected);
    travel(owner, admitted, SITES[0].0).await?;
    assert_eq!(chart(owner, admitted, 12).await?, UseDisposition::Committed);
    assert_eq!(state(SITES[0].1).await?, 0);
    for (cell, key) in SITES {
        travel(owner, admitted, cell).await?;
        assert_eq!(chart(owner, admitted, 20).await?, UseDisposition::Committed);
        assert_eq!(state(key).await?, 1);
        assert_eq!(chart(owner, admitted, 20).await?, UseDisposition::Rejected);
    }
    travel(owner, admitted, UDU).await?;
    for keyword in ["hi", "mission"] {
        let command = admitted.continuity.next_command_id;
        talk(owner, admitted, udu, command, keyword).await?;
    }
    assert_eq!(quantity(h, owner, CHART).await?, 0);
    assert_eq!(state("observatory").await?, 8);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "The Moonfall Observatory",
        true,
    )
    .await?;
    assert!(journal.contains("completed chart"), "{journal}");
    Ok(())
}
