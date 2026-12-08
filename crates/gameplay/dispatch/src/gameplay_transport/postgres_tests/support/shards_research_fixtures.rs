use super::classic_quests_fixtures::{install_published, talk, talk_expecting, travel};
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{input_item, native_journal_description_and_resume, wire};
use super::questpc8_authored_programmes_fixtures::{object_target, step, use_target};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Offering, Position};
use oteryn_protocol_oteryn::npc_service::NpcIntentDisposition;
use oteryn_protocol_oteryn::world_object::{
    COMMAND_TYPE_USE_INTENT, MapUseTarget, UseDisposition, UseIntent, UseTarget, decode_use_result,
    encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::{CAPABILITY_DIAGONAL_MOVEMENT_V1, StepDirection};

pub(super) const NAME: &str = "authored-shards-marapur-research";
pub(super) const SEALING: &str = "citadel-seal-runes";
pub(super) const WITHIN_TIDES: &str = "within-the-tides-asuri-investigation";
const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
const GAUGE: u32 = 53783;
const KNIFE: u32 = 9598;
const TIDE_VEIL: u32 = 53692;
const WHISPER_REED: u32 = 53693;
const CITADEL_KEY: u32 = 54262;
const CONTACTS: [&str; 8] = [
    "oteryn:npc.saraki",
    "oteryn:npc.sundara",
    "oteryn:npc.tarisu",
    "oteryn:npc.dhira",
    "oteryn:npc.udu",
    "oteryn:npc.sharai",
    "oteryn:npc.javala",
    "oteryn:npc.niral",
];

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) const START: Position = at(33721, 32764, -4);
const SUNDARA: Position = at(33823, 32773, -4);
const TARISU: Position = at(33798, 32860, -6);
const DHIRA: Position = at(33727, 32861, -7);
const UDU: Position = at(33848, 32788, -2);
const LAGOON: Position = at(33901, 32839, -7);
const SOUTH_GARDEN: Position = at(33907, 32784, -7);
const NORTH_GARDEN: Position = at(33900, 32765, -7);
const VEIL: Position = at(33862, 32838, -7);
const REED: Position = at(33882, 32823, -7);
const REFINER: Position = at(33775, 32853, -7);
const CRATER_APPROACH: Position = at(33878, 32679, -7);
const SHARAI: Position = at(33875, 32661, -5);
const ROCKS: Position = at(33894, 32713, -7);
const ROCKS_APPROACH: Position = at(33893, 32713, -7);
const CITADEL_LANDING: Position = at(33894, 32713, -8);
const SHARD_APPROACH: Position = at(33882, 32669, -8);
const DOOR: Position = at(33899, 32666, -8);
const DOOR_APPROACH: Position = at(33899, 32667, -8);
const JAVALA: Position = at(33889, 32655, -8);
const LOWER_HALLS: Position = at(33898, 32664, -9);
const PLINTH: Position = at(33881, 32685, -9);
const RED: Position = at(33878, 32685, -9);
const TURQUOISE: Position = at(33880, 32685, -9);
const VIOLET: Position = at(33877, 32687, -9);
const SEALED_DOOR: Position = at(33874, 32686, -9);
const SMALL_APPARATUS: Position = at(33874, 32661, -9);
const LARGE_APPARATUS: Position = at(33868, 32663, -9);
const NIRAL: Position = at(33028, 32914, -9);
const RAKESH_APPROACH: Position = at(33038, 32964, -8);
const RAKESH_LAIR: Position = at(33045, 32988, -8);
const FLASK_PILE: Position = at(32971, 32981, -7);
const FLASK_APPROACH: Position = at(32971, 32982, -7);
const LAVA_POOL: Position = at(33098, 32947, -6);
pub(super) const TARUN_APPROACH: Position = at(32976, 32716, -7);
const ORNATE_CASE: Position = at(32956, 32673, -3);
pub(super) const SEAL_APPROACH: Position = at(33881, 32676, -9);
const SEAL_PLATES: [(Position, Position, u16); 4] = [
    (at(33880, 32676, -9), at(33881, 32676, -9), 54575),
    (at(33868, 32664, -9), at(33867, 32664, -9), 54573),
    (at(33868, 32676, -9), at(33867, 32676, -9), 54572),
    (at(33880, 32664, -9), at(33881, 32664, -9), 54574),
];
const CASE_APPROACH: Position = at(32957, 32673, -3);
const GILMAK_APPROACH: Position = at(32933, 32670, -5);
const LAVA_APPROACH: Position = at(33097, 32947, -6);

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {

    if start == TARUN_APPROACH {
        return super::qc_pinned_world::crop(native, start, &[ORNATE_CASE, GILMAK_APPROACH]);
    }
    super::qc_pinned_world::crop(
        native,
        start,
        &[
            SUNDARA,
            TARISU,
            DHIRA,
            UDU,
            LAGOON,
            SOUTH_GARDEN,
            NORTH_GARDEN,
            VEIL,
            REED,
            REFINER,
            CRATER_APPROACH,
            SHARAI,
            ROCKS,
            CITADEL_LANDING,
            SHARD_APPROACH,
            DOOR,
            JAVALA,
            LOWER_HALLS,
            PLINTH,
            SEALED_DOOR,
            SMALL_APPARATUS,
            LARGE_APPARATUS,
            NIRAL,
            RAKESH_APPROACH,
            RAKESH_LAIR,
            FLASK_PILE,
            LAVA_POOL,
            SEAL_PLATES[0].0,
            SEAL_PLATES[1].0,
            SEAL_PLATES[2].0,
            SEAL_PLATES[3].0,
        ],
    )
}

async fn quantity(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: u32,
) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 AND i.definition_production_key=$3",
    )
    .bind(id(41).as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?)
}

async fn interact(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    tool: u32,
    target: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    interact_from(owner, admitted, tool, at(target.x - 1, target.y, target.floor), target, ordinal)
        .await
}

async fn interact_from(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    tool: u32,
    approach: Position,
    target: Position,
    ordinal: u8,
) -> TestResult<UseDisposition> {
    travel(owner, admitted, approach).await?;
    let input = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| {
            index.definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{tool}"),
                "definition-r1",
            )
        })
        .ok_or("the exact Marapur research tool")?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("Marapur research tool clock")?;
    let tile = TilePos {
        x: target.x,
        y: target.y,
        floor: target.floor,
    };
    let target = object_target(owner, tile, ordinal)?;
    let frame = encode_item_use_intent(&UseIntent {
        target: UseTarget::ItemByDefinition(input),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with_position: None,
    })
    .map_err(debug)?;
    let id = admitted.continuity.next_command_id;
    let reply = wire(owner, admitted, id, COMMAND_TYPE_USE_INTENT, frame).await?;
    decode_use_result(&reply).map_err(debug)
}

async fn stage(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar::<_, i64>(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1), 0)",
    )
    .bind(STORY)
    .fetch_one(&h.pool)
    .await?)
}

pub(super) fn enable_native_views(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use crate::gameplay_transport::capabilities::SelectedCapabilities;
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.extend([
        oteryn_protocol_oteryn::item_view::CAPABILITY_ITEM_VIEW_MOVE_V1,
        oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        oteryn_protocol_oteryn::world_interaction::CAPABILITY_WORLD_INTERACTION_V1,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
        oteryn_protocol_oteryn::world_map::CAPABILITY_WORLD_MAP_VIEW_V1,
        oteryn_protocol_oteryn::world_spatial_entities::CAPABILITY_WORLD_SPATIAL_ENTITIES,
        CAPABILITY_DIAGONAL_MOVEMENT_V1,
    ]);
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &capabilities)
            .ok_or("Marapur research capabilities")?;
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [saraki, sundara, tarisu, dhira, udu, sharai, javala, niral] =
        install_published(owner, admitted, CONTACTS, &npcs).await?;
    let actor = admitted.runtime_actor.ok_or("Marapur player")?;
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, owner.character, 250)
        .await?;
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );

    talk(owner, admitted, saraki, 3500, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        saraki,
        3501,
        "moon",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(stage(h).await?, 0, "neither parent quest can be skipped");
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions(
        h,
        owner,
        admitted,
        &[(STORY.into(), 0)],
        &[
            "oteryn:quest.grimvale_quest".into(),
            "oteryn:quest.within_the_tides_quest".into(),
        ],
        119,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    talk(owner, admitted, saraki, 3502, "moon").await?;
    assert_eq!(stage(h).await?, 1);

    talk_expecting(owner, admitted, saraki, 3503, "moon", NpcIntentDisposition::Rejected).await?;
    assert_eq!(stage(h).await?, 1, "Saraki requires real observations");
    travel(owner, admitted, SUNDARA).await?;
    talk(owner, admitted, sundara, 3504, "hi").await?;
    talk(owner, admitted, sundara, 3505, "yukti").await?;
    travel(owner, admitted, TARISU).await?;
    talk(owner, admitted, tarisu, 3506, "hi").await?;
    talk(owner, admitted, tarisu, 3507, "tides").await?;
    assert_eq!(quantity(h, owner, GAUGE).await?, 1);
    for (marker, ordinal) in [(LAGOON, 2), (SOUTH_GARDEN, 2), (NORTH_GARDEN, 1)] {
        assert_eq!(
            interact(owner, admitted, GAUGE, marker, ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            quantity(h, owner, GAUGE).await?,
            1,
            "measuring does not consume the gauge"
        );
    }

    travel(owner, admitted, DHIRA).await?;
    talk(owner, admitted, dhira, 3508, "hi").await?;
    talk(owner, admitted, dhira, 3509, "plants").await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "Marapur research fence")?
        .ok_or("Marapur custody")?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: DHIRA,
            item: format!("oteryn:item.tibia.i{KNIFE}"),
            count: 1,
        },
        14,
        true,
    )
    .await?;
    for (plant, ordinal, sample) in [(VEIL, 1, TIDE_VEIL), (REED, 2, WHISPER_REED)] {
        assert_eq!(
            interact(owner, admitted, KNIFE, plant, ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, sample).await?, 1);
        assert_eq!(
            interact(owner, admitted, sample, REFINER, 2).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, sample).await?, 0);
        assert_eq!(quantity(h, owner, KNIFE).await?, 1);
    }

    travel(owner, admitted, START).await?;
    talk(owner, admitted, saraki, 3510, "hi").await?;
    talk(owner, admitted, saraki, 3511, "moon").await?;
    assert_eq!(stage(h).await?, 2);
    travel(owner, admitted, UDU).await?;
    talk(owner, admitted, udu, 3512, "hi").await?;
    talk(owner, admitted, udu, 3513, "moon").await?;
    assert_eq!(stage(h).await?, 3);
    assert!(
        owner
            .runtime
            .lock()
            .await
            .player_control_facts(actor, admitted.game_session_id)
            .is_ok()
    );
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Shards of a Broken Moon",
        "Research in Marapur",
        true,
    )
    .await?;
    assert!(journal.contains("Emerald Gardens"), "{journal}");
    visit_citadel(owner, admitted, h, sharai).await?;
    open_lower_citadel(owner, admitted, h, javala).await?;
    investigate_laboratory(owner, admitted, h, sharai).await?;
    defeat_rakesh(owner, admitted, h, niral).await?;
    collect_and_bless_lava(owner, admitted, h, niral).await?;
    seal_moonsilver(owner, admitted, h).await
}

async fn visit_citadel(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    sharai: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    let actor = admitted.runtime_actor.ok_or("Citadel actor")?;
    travel(owner, admitted, SHARAI).await?;
    talk(owner, admitted, sharai, 3514, "hi").await?;
    talk_expecting(
        owner,
        admitted,
        sharai,
        3515,
        "moon",
        NpcIntentDisposition::Rejected,
    )
    .await?;
    assert_eq!(
        stage(h).await?,
        3,
        "Sharai requires discovery of the crater"
    );
    travel(owner, admitted, CRATER_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::NorthWest).await?;
    assert_eq!(stage(h).await?, 4);
    travel(owner, admitted, ROCKS_APPROACH).await?;
    let target = object_target(
        owner,
        TilePos {
            x: ROCKS.x,
            y: ROCKS.y,
            floor: ROCKS.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        stage(h).await?,
        4,
        "the runes do not reveal a passage before Sharai"
    );

    travel(owner, admitted, SHARAI).await?;
    talk(owner, admitted, sharai, 3516, "hi").await?;
    talk(owner, admitted, sharai, 3517, "moon").await?;
    assert_eq!(stage(h).await?, 5);
    travel(owner, admitted, ROCKS_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Committed
    );
    assert_eq!(stage(h).await?, 6);
    assert_eq!(
        owner
            .runtime
            .lock()
            .await
            .read_actor_position(actor)
            .map_err(debug)?
            .position(),
        local(CITADEL_LANDING)
    );

    travel(owner, admitted, SHARD_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::West).await?;
    assert_eq!(stage(h).await?, 7);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Shards of a Broken Moon",
        "The Sunken Citadel",
        true,
    )
    .await?;
    assert!(journal.contains("You found the moon shard"), "{journal}");
    Ok(())
}

async fn open_lower_citadel(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    javala: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    let actor = admitted.runtime_actor.ok_or("Citadel player")?;
    travel(owner, admitted, DOOR_APPROACH).await?;
    let door = object_target(owner, TilePos { x: DOOR.x, y: DOOR.y, floor: DOOR.floor }, 1)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(use_target(owner, admitted, command, &door).await?, UseDisposition::Committed);
    assert_eq!(stage(h).await?, 8);
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        local(DOOR_APPROACH),
        "knocking reveals Javala without opening her door"
    );
    assert_eq!(quantity(h, owner, CITADEL_KEY).await?, 0);
    assert_eq!(
        interact_from(owner, admitted, KNIFE, DOOR_APPROACH, DOOR, 1).await?,
        UseDisposition::NothingToUse,
        "an unrelated carried tool cannot open the lower halls"
    );
    assert_eq!(stage(h).await?, 8);

    travel(owner, admitted, JAVALA).await?;
    talk(owner, admitted, javala, 3518, "hi").await?;
    talk(owner, admitted, javala, 3519, "moon").await?;
    assert_eq!(stage(h).await?, 9);
    assert_eq!(quantity(h, owner, CITADEL_KEY).await?, 1);
    let journal = native_journal_description_and_resume(
        owner, admitted, "Shards of a Broken Moon", "A Dangerous Alliance", false,
    ).await?;
    assert!(journal.contains("Use Javala's key"), "{journal}");

    for _ in 0..2 {
        assert_eq!(
            interact_from(owner, admitted, CITADEL_KEY, DOOR_APPROACH, DOOR, 1).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
            local(LOWER_HALLS),
        );
        assert_eq!(stage(h).await?, 10);
        assert_eq!(quantity(h, owner, CITADEL_KEY).await?, 1);
    }
    let journal = native_journal_description_and_resume(
        owner, admitted, "Shards of a Broken Moon", "A Dangerous Alliance", true,
    ).await?;
    assert!(journal.contains("You used Javala's key"), "{journal}");
    Ok(())
}

async fn use_native_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    target: Position,
    approach: Position,
) -> TestResult<UseDisposition> {
    travel(owner, admitted, approach).await?;
    let object = object_target(
        owner,
        TilePos { x: target.x, y: target.y, floor: target.floor },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    use_target(owner, admitted, command, &object).await
}

async fn investigate_laboratory(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    sharai: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;

    const fn south(position: Position) -> Position {
        Position { y: position.y + 1, ..position }
    }
    const fn west(position: Position) -> Position {
        Position { x: position.x - 1, ..position }
    }
    // This day starts with red, then turquoise and violet. The next day changes the order.
    let _clock = h.root.scoped_test_quest_clock(21_000 * 86_400)?;
    let red = (RED, south(RED));
    let turquoise = (TURQUOISE, south(TURQUOISE));
    let violet = (VIOLET, at(33878, 32687, -9));
    assert_eq!(
        use_native_object(owner, admitted, SMALL_APPARATUS, west(SMALL_APPARATUS)).await?,
        UseDisposition::Rejected,
        "entering the Citadel alone cannot advance the laboratory investigation"
    );
    assert_eq!(
        use_native_object(owner, admitted, SEALED_DOOR, south(SEALED_DOOR)).await?,
        UseDisposition::Rejected
    );
    assert_eq!(
        use_native_object(owner, admitted, PLINTH, south(PLINTH)).await?,
        UseDisposition::Committed
    );
    for (color, approach) in [red, violet, turquoise] {
        assert_eq!(
            use_native_object(owner, admitted, color, approach).await?,
            UseDisposition::Committed
        );
    }
    assert_eq!(
        use_native_object(owner, admitted, SEALED_DOOR, south(SEALED_DOOR)).await?,
        UseDisposition::Rejected,
        "wrong input resets the sequence"
    );
    for (color, approach) in [red, turquoise, violet] {
        assert_eq!(
            use_native_object(owner, admitted, color, approach).await?,
            UseDisposition::Committed
        );
    }
    assert_eq!(
        use_native_object(owner, admitted, SEALED_DOOR, south(SEALED_DOOR)).await?,
        UseDisposition::Committed
    );
    let actor = admitted.runtime_actor.ok_or("Citadel laboratory player")?;
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        local(at(33874, 32685, -9))
    );
    for apparatus in [SMALL_APPARATUS, LARGE_APPARATUS] {
        assert_eq!(
            use_native_object(owner, admitted, apparatus, west(apparatus)).await?,
            UseDisposition::Committed
        );
    }
    travel(owner, admitted, SHARAI).await?;
    talk(owner, admitted, sharai, 3520, "hi").await?;
    talk(owner, admitted, sharai, 3521, "moon").await?;
    assert_eq!(stage(h).await?, 11);
    let journal = native_journal_description_and_resume(
        owner, admitted, "Shards of a Broken Moon", "The Citadel Laboratory", true,
    ).await?;
    assert!(journal.contains("Niral in Oskayaat"), "{journal}");
    Ok(())
}

async fn defeat_rakesh(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    niral: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;

    const RAKESH: &str = "oteryn:creature.rakesh_moonfang";
    const SPAWN: Position = at(33048, 32990, -8);
    let actor = admitted.runtime_actor.ok_or("Rakesh player")?;
    let creature = |runtime: &crate::foundation::ChannelRuntimeV1| {
        runtime.positioned_melee_census().map(|actors| {
            actors.into_iter().find_map(|(candidate, position, session)| {
                (session.is_none() && position.position() == local(SPAWN)
                    && runtime.live_creature_health(candidate).is_some())
                    .then_some(candidate)
            })
        })
    };

    travel(owner, admitted, RAKESH_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    {
        let runtime = owner.runtime.lock().await;
        assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), local(RAKESH_APPROACH));
        assert_eq!(creature(&runtime).map_err(debug)?, None);
    }
    assert_eq!(stage(h).await?, 11);
    travel(owner, admitted, NIRAL).await?;
    talk(owner, admitted, niral, 3530, "hi").await?;
    talk(owner, admitted, niral, 3531, "moon").await?;
    assert_eq!(stage(h).await?, 12);
    travel(owner, admitted, RAKESH_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::East).await?;
    let target = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(runtime.read_actor_position(actor).map_err(debug)?.position(), local(RAKESH_LAIR));
        let target = creature(&runtime).map_err(debug)?.ok_or("live Rakesh Moonfang")?;
        assert_eq!(runtime.live_creature_health(target), Some(25_500));
        target
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(
        owner, admitted, target, 3532, RAKESH,
    ).await?;
    assert_eq!(stage(h).await?, 13);
    assert_eq!(
        sqlx::query_scalar::<_, i64>(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        ).bind("oteryn:quest-transition/native-kills/shards-rakesh-moonfang")
            .fetch_one(&h.pool).await?,
        1,
    );
    travel(owner, admitted, at(33043, 32985, -8)).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::South).await?;
    assert_eq!(
        owner.runtime.lock().await.read_actor_position(actor).map_err(debug)?.position(),
        local(at(33040, 32962, -8)),
    );
    travel(owner, admitted, NIRAL).await?;
    talk(owner, admitted, niral, 3533, "hi").await?;
    talk(owner, admitted, niral, 3534, "moon").await?;
    assert_eq!(stage(h).await?, 14);
    let journal = native_journal_description_and_resume(
        owner, admitted, "Shards of a Broken Moon", "Defeat Rakesh Moonfang", true,
    ).await?;
    assert!(journal.contains("blue lava"), "{journal}");
    Ok(())
}

async fn collect_and_bless_lava(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    niral: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    const EMPTY_FLASK: u32 = 53696;
    const BLUE_LAVA: u32 = 54564;
    const BLESSED_LAVA: u32 = 54566;
    const MOON_MIRROR: &str = "oteryn:item.tibia.i25975";

    assert_eq!(
        use_native_object(owner, admitted, FLASK_PILE, FLASK_APPROACH).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "Moon Mirror inventory fence")?.ok_or("Moon Mirror inventory fence")?;
    input_item(
        owner, fence.item_fence(), &Offering {
            item: MOON_MIRROR.into(), count: 1, position: FLASK_APPROACH,
        }, 800, true,
    ).await?;
    let mirror = sqlx::query_scalar::<_, Vec<u8>>(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE definition_production_key=$1 AND lifecycle=1",
    ).bind(MOON_MIRROR).fetch_one(&h.pool).await?;
    assert_eq!(
        interact_from(owner, admitted, EMPTY_FLASK, LAVA_APPROACH, LAVA_POOL, 0).await?,
        UseDisposition::Rejected,
        "a Moon Mirror in the backpack does not protect against the heat",
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 0);
    assert_eq!(stage(h).await?, 14);
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "Moon Mirror equipment fence")?.ok_or("Moon Mirror equipment fence")?;
    let equipment = crate::gameplay_transport::equipment_move::move_equipment(
        owner,
        admitted.runtime_actor.ok_or("player with Moon Mirror")?,
        UseCommand {
            game_session_id: admitted.game_session_id, command_id: 3540,
            item_fence: Some(fence.item_fence()),
        },
        EquipmentMove::Equip {
            item: ItemKey::Instance(mirror.try_into().map_err(|_| "Moon Mirror instance id")?),
            to: EquipmentSlot::Ammo,
        },
    ).await;
    assert!(matches!(equipment, EquipmentMoveResult::Committed));
    assert_eq!(
        interact_from(owner, admitted, EMPTY_FLASK, LAVA_APPROACH, LAVA_POOL, 0).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 0);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 1);
    assert_eq!(stage(h).await?, 15);
    travel(owner, admitted, NIRAL).await?;
    talk(owner, admitted, niral, 3541, "hi").await?;
    talk(owner, admitted, niral, 3542, "moon").await?;
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 0);
    assert_eq!(quantity(h, owner, BLESSED_LAVA).await?, 1);
    assert_eq!(stage(h).await?, 16);
    let journal = native_journal_description_and_resume(
        owner, admitted, "Shards of a Broken Moon", "Blue Lava", true,
    ).await?;
    assert!(journal.contains("four runes"), "{journal}");
    Ok(())
}

pub(super) async fn investigate_asuri(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const LOST_BROTHER: &str = "oteryn:quest-progress/quest/u10_80/the_lost_brother_quest";
    const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
    const TITLE: &str = "Within the Tides Quest";
    const MISSION: &str = "The Moonlight Aster's Letter";
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    assert!(
        owner.session_premium_gate(admitted.game_session_id).await.premium_current(),
        "Tarun's investigation begins on a Premium account"
    );

    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [tarun, gilmak] = install_published(
        owner, admitted, ["oteryn:npc.tarun", "oteryn:npc.gilmak_copperbeard"], &npcs,
    ).await?;
    talk(owner, admitted, tarun, 3600, "hi").await?;
    talk_expecting(owner, admitted, tarun, 3601, "asuri", NpcIntentDisposition::Rejected).await?;
    talk_expecting(owner, admitted, tarun, 3602, "yes", NpcIntentDisposition::Rejected).await?;
    assert_eq!(quantity(h, owner, 639).await?, 0);

    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h, owner, admitted, &[(LOST_BROTHER.into(), 3)], 120,
    ).await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    let offer = talk(owner, admitted, tarun, 3603, "asuri").await?;
    assert!(offer.join(" ").contains("return to the palace"));
    let decline = talk(owner, admitted, tarun, 3604, "no").await?;
    assert_eq!(decline, ["As you wish."]);
    let stale_acceptance = talk(owner, admitted, tarun, 3605, "yes").await?;
    assert!(stale_acceptance.is_empty());
    let investigation_started: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM game_character_quest_tracks
         WHERE track_key=$1 AND character_id=encode($2,'hex')::uuid AND value>0)",
    )
    .bind(STORY)
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert!(!investigation_started, "a discarded offer cannot begin the investigation");
    talk(owner, admitted, tarun, 3606, "asuri").await?;
    talk(owner, admitted, tarun, 3607, "yes").await?;
    let track = || async {
        let value: i64 = sqlx::query_scalar(
            "SELECT value FROM game_character_quest_tracks WHERE track_key=$1
             AND character_id=encode($2,'hex')::uuid",
        ).bind(STORY).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        Ok::<_, sqlx::Error>(value)
    };
    assert_eq!(track().await?, 1);
    let opening = native_journal_description_and_resume(owner, admitted, TITLE, MISSION, false).await?;
    assert!(opening.contains("Ornate Case"), "{opening}");

    travel(owner, admitted, CASE_APPROACH).await?;
    let target = object_target(owner, TilePos { x: ORNATE_CASE.x, y: ORNATE_CASE.y, floor: ORNATE_CASE.floor }, 2)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(use_target(owner, admitted, command, &target).await?, UseDisposition::Committed);
    assert_eq!(quantity(h, owner, 639).await?, 1);
    assert_eq!(track().await?, 2);
    let letter: String = sqlx::query_scalar(
        "SELECT t.text FROM game_item_texts t JOIN game_item_instances i USING(item_instance_id)
         WHERE i.definition_production_key='oteryn:item.tibia.i639' AND i.lifecycle=1",
    ).fetch_one(&h.pool).await?;
    assert!(letter.contains("peacock, flamingo and swan") && letter.ends_with("The Moonlight Aster"));
    let command = admitted.continuity.next_command_id;
    assert_eq!(use_target(owner, admitted, command, &target).await?, UseDisposition::Rejected);
    assert_eq!(quantity(h, owner, 639).await?, 1);

    travel(owner, admitted, TARUN_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, tarun, command, "hi").await?;
    let report = talk(owner, admitted, tarun, command + 1, "asuri").await?;
    assert!(report.join(" ").contains("Nagas"));
    assert_eq!(track().await?, 3);
    let reported = native_journal_description_and_resume(owner, admitted, TITLE, MISSION, false).await?;
    assert!(reported.contains("Gilmak Copperbeard"), "{reported}");

    travel(owner, admitted, GILMAK_APPROACH).await?;
    talk(owner, admitted, gilmak, 3610, "hi").await?;
    let clues = talk(owner, admitted, gilmak, 3611, "nagas").await?.join(" ");
    assert!(clues.contains("Darama") && clues.contains("Folda") && clues.contains("Stonehome"));
    assert_eq!(track().await?, 4);
    let clues = native_journal_description_and_resume(owner, admitted, TITLE, MISSION, true).await?;
    assert!(clues.contains("three Asuri princesses"), "{clues}");
    Ok(())
}

pub(super) async fn seal_with_saved_blessed_flask(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    assert!(owner.session_premium_gate(admitted.game_session_id).await.premium_current());
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, owner.character, 250)
        .await?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites_and_completions(
        h,
        owner,
        admitted,
        &[(STORY.into(), 16)],
        &[
            "oteryn:quest.grimvale_quest".into(),
            "oteryn:quest.within_the_tides_quest".into(),
        ],
        121,
    )
    .await?;
    owner.refresh_quest_session(admitted.game_session_id, false).await;
    assert_eq!(stage(h).await?, 16);
    let fence = owner.current_quest_fence(admitted.game_session_id).await
        .map_err(|()| "blessed flask inventory fence")?.ok_or("blessed flask inventory fence")?;
    input_item(owner, fence.item_fence(), &Offering {
        item: "oteryn:item.tibia.i54566".into(), count: 1, position: SEAL_APPROACH,
    }, 820, true).await?;
    seal_moonsilver(owner, admitted, h).await
}

async fn seal_moonsilver(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    const BLESSED_LAVA: u32 = 54566;
    const EMPTY_FLASK: u32 = 53696;
    for (index, (plate, approach, glyph)) in SEAL_PLATES.into_iter().enumerate() {
        assert_eq!(
            interact_from(owner, admitted, BLESSED_LAVA, approach, plate, 0).await?,
            UseDisposition::Committed,
            "native glyph {glyph}",
        );
        let position = TilePos { x: plate.x, y: plate.y, floor: plate.floor };
        let map = owner.bundle_map().ok_or("Citadel map projection")?;
        assert!(map.facts.movement_item_entries().iter().any(|(cell, item)| {
            *cell == position && item.facts.appearance_id == glyph && !item.facts.pickupable
        }));
        if index == 0 {
            assert_eq!(
                interact_from(owner, admitted, BLESSED_LAVA, approach, plate, 0).await?,
                UseDisposition::Rejected,
                "one plate cannot satisfy the ritual twice",
            );
        }
        if index < SEAL_PLATES.len() - 1 {
            assert_eq!(quantity(h, owner, BLESSED_LAVA).await?, 1);
            assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 0);
            assert_eq!(stage(h).await?, 16);
        }
    }
    assert_eq!(quantity(h, owner, BLESSED_LAVA).await?, 0);
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    assert_eq!(stage(h).await?, 17);
    let journal = native_journal_description_and_resume(
        owner, admitted, "Shards of a Broken Moon", "Sabotage", true,
    ).await?;
    assert!(journal.contains("the princess"), "{journal}");
    Ok(())
}
