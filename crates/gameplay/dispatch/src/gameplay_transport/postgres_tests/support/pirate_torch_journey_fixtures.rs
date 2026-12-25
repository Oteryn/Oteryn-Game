use super::classic_quests_fixtures::{install_published, talk, talk_expecting};
use super::fixture::{Harness, debug};
use super::l6_paradox_native_fixtures::at;
use super::m39_bone_journey_fixtures::{carried, stage};
use super::quest_world_callbacks_fixtures::{native_journal_description, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::questpc8_mystery_geometry_fixtures::arrive;
use super::questpc8_venore_fixtures::arrive_near;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use oteryn_protocol_oteryn::world_spatial_entities::EntityRef;

pub(super) const NAME: &str = "pirate-torch-voyage";
const SMARALDA: &str = "oteryn:npc.smaralda";
const SCUM: &str = "oteryn:creature.spectral_scum";
const RAT: &str = "oteryn:creature.ghost_rat";
const CAPTURES: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/captures";
const VOYAGE: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/voyage";
const DECK_ADMITTED: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/deck-admitted";
const DECK_PIRATES: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/deck-pirates";
const RATS: &str = "oteryn:quest-progress/authored/a_pirate_s_death_to_me/rats";
const BAG: u32 = 12237;
const DUSTER: u32 = 12123;

const fn position(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) const START: Position = position(32230, 32294, -7);
const BALL: Position = position(32230, 32295, -7);
const UPPER: Position = position(20738, 20741, -14);
const LOWER: Position = position(20748, 20741, -15);
const DUSTER_CRATE: Position = position(20745, 20739, -15);

fn tile(at: Position) -> TilePos {
    TilePos {
        x: at.x,
        y: at.y,
        floor: at.floor,
    }
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, START, &[UPPER, LOWER])
}

async fn walk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    to: StepDirection,
) -> TestResult {
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, to).await
}

async fn use_world(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    let target = object_target(owner, tile(at), ordinal)?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &target).await
}

async fn clear_roster(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    creature: &str,
    item: u32,
    track: &str,
    count: usize,
) -> TestResult {
    let roster = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(roster.len(), count);
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    let tool = native
        .item_index()
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{item}"),
                "definition-r1",
            )
        })
        .ok_or("native selected quest tool")?;
    for (index, member) in roster.iter().enumerate() {
        let target = {
            let runtime = owner.runtime.lock().await;
            assert!(runtime.matches_live_creature_identity(member.actor, creature.as_bytes()));
            runtime
                .read_actor_position(member.actor)
                .map_err(debug)?
                .position()
        };
        arrive_near(
            owner,
            admitted,
            tile(position(
                u16::try_from(target.x)?,
                u16::try_from(target.y)?,
                -i8::try_from(target.floor)?,
            )),
        )
        .await?;
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("quest action clock")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::ItemByDefinition(tool),
            use_with: Some(EntityRef {
                identity: member.actor.placement_identity(),
                generation: member.generation,
            }),
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        let next = admitted.continuity.next_command_id;
        let response = wire(owner, admitted, next, COMMAND_TYPE_USE_INTENT, payload).await?;
        assert_eq!(
            decode_use_result(&response).map_err(debug)?,
            UseDisposition::Committed
        );
        assert_eq!(stage(h, track).await?, Some(i64::try_from(index + 1)?));
        assert_eq!(
            carried(h, item).await?,
            1,
            "the next creature can use the same tool"
        );
        assert!(
            !owner
                .runtime
                .lock()
                .await
                .matches_live_creature_identity(member.actor, creature.as_bytes())
        );
    }
    assert!(
        owner
            .runtime
            .lock()
            .await
            .visible_entities()
            .creatures
            .is_empty()
    );
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .ok_or("native")?;
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let placements = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    install_published(owner, admitted, [SMARALDA], &placements).await?;
    // The World publishes two Smaraldas. The one at 32235,32289 stands five tiles from
    // START, outside the talk range, so take the one beside the crystal ball by its cell.
    let smaralda = owner
        .runtime
        .lock()
        .await
        .visible_entities()
        .npcs
        .into_iter()
        .find(|npc| (npc.position.x, npc.position.y) == (32231, 32295))
        .map(|npc| EntityRef {
            identity: npc.actor.placement_identity(),
            generation: npc.generation,
        })
        .ok_or("the Smaralda beside the crystal ball")?;

    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    let required = [
        oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
    ];
    capabilities.extend(required);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("pirate capabilities")?;
    for capability in required {
        assert!(
            admitted
                .continuity
                .selected_capabilities
                .contains(capability)
        );
    }

    assert_eq!(
        use_world(owner, admitted, BALL, 2).await?,
        UseDisposition::Rejected
    );
    talk(owner, admitted, smaralda, 200, "hi").await?;
    let torch = talk(owner, admitted, smaralda, 201, "torch mark").await?;
    assert!(torch.iter().any(|line| line.contains("Torch")));
    talk(owner, admitted, smaralda, 202, "join").await?;
    talk(owner, admitted, smaralda, 203, "yes").await?;
    assert_eq!(carried(h, BAG).await?, 1);
    arrive(owner, admitted, tile(position(32231, 32293, -7))).await?;
    walk(owner, admitted, StepDirection::North).await?;
    clear_roster(owner, admitted, h, SCUM, BAG, CAPTURES, 5).await?;

    arrive(owner, admitted, tile(START)).await?;
    talk(owner, admitted, smaralda, 204, "hi").await?;
    let board = talk(owner, admitted, smaralda, 205, "join").await?;
    assert!(
        board
            .iter()
            .any(|line| line.contains("caught five Spectral Scum"))
    );
    assert_eq!(
        use_world(owner, admitted, BALL, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(at(owner, admitted).await?, UPPER);
    arrive(owner, admitted, tile(position(20742, 20741, -14))).await?;
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(stage(h, VOYAGE).await?, Some(4));
    arrive(owner, admitted, tile(position(20748, 20741, -14))).await?;
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, LOWER);
    assert_eq!(stage(h, DECK_ADMITTED).await?, Some(1));
    let first_visit = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(first_visit.len(), 6);
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, position(20748, 20741, -14));
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, LOWER);
    assert_eq!(stage(h, DECK_ADMITTED).await?, Some(1));
    {
        let runtime = owner.runtime.lock().await;
        assert!(
            first_visit
                .iter()
                .all(|member| !runtime.contains_live_creature(member.actor))
        );
        assert_eq!(runtime.visible_entities().creatures.len(), 6);
    }
    arrive(owner, admitted, tile(position(20744, 20739, -15))).await?;
    assert_eq!(
        use_world(owner, admitted, DUSTER_CRATE, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(carried(h, DUSTER).await?, 1);
    let deck = owner.runtime.lock().await.visible_entities().creatures;
    assert_eq!(deck.len(), 6);
    for (index, member) in deck.iter().enumerate() {
        let is_pirate = owner
            .runtime
            .lock()
            .await
            .matches_live_creature_identity(member.actor, SCUM.as_bytes());
        if is_pirate {
            let command = admitted.continuity.next_command_id;
            super::grizzly_npc_fixtures::questpc8_campaign::lethal(
                owner,
                admitted,
                member.actor,
                SCUM,
                command,
                1 + u16::try_from(index)?,
            )
            .await?;
        }
    }
    assert_eq!(stage(h, DECK_PIRATES).await?, Some(3));
    clear_roster(owner, admitted, h, RAT, DUSTER, RATS, 3).await?;

    arrive(owner, admitted, tile(LOWER)).await?;
    walk(owner, admitted, StepDirection::East).await?;
    assert_eq!(at(owner, admitted).await?, position(20748, 20741, -14));
    arrive(owner, admitted, tile(UPPER)).await?;
    walk(owner, admitted, StepDirection::West).await?;
    assert_eq!(at(owner, admitted).await?, START);
    talk(owner, admitted, smaralda, 206, "hi").await?;
    let rewarded = talk(owner, admitted, smaralda, 207, "report").await?;
    assert!(
        rewarded
            .iter()
            .any(|line| line.contains("lower deck is safe"))
    );
    assert_eq!(stage(h, VOYAGE).await?, Some(6));
    talk_expecting(
        owner,
        admitted,
        smaralda,
        208,
        "report",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    for (item, quantity) in [(5927, 1), (3035, 20), (14751, 1)] {
        assert_eq!(carried(h, item).await?, quantity);
    }
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let journal = native_journal_description(
        owner,
        *admitted,
        "A Pirate's Death to Me",
        "The Torch voyage",
        true,
    )
    .await?;
    assert!(journal.contains("Smaralda"));
    Ok(())
}
