use super::classic_quests_fixtures::{install_published, talk, talk_expecting};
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
pub(super) const FULL_VARIANT: &str = "full";
pub(super) const SEALING: &str = "citadel-seal-runes";
pub(super) const WITHIN_TIDES: &str = "within-the-tides-asuri-investigation";
const STORY: &str = "oteryn:quest-progress/authored/shards-of-a-broken-moon/story";
const GAUGE: u32 = 53783;
const KNIFE: u32 = 9598;
const TIDE_VEIL: u32 = 53692;
const WHISPER_REED: u32 = 53693;
const CITADEL_KEY: u32 = 54262;
const CONTACTS: [&str; 9] = [
    "oteryn:npc.saraki",
    "oteryn:npc.sundara",
    "oteryn:npc.tarisu",
    "oteryn:npc.dhira",
    "oteryn:npc.udu",
    "oteryn:npc.sharai",
    "oteryn:npc.javala",
    "oteryn:npc.niral",
    "oteryn:npc.nilavarna",
];

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

pub(super) const START: Position = at(33721, 32764, -4);
const SUNDARA: Position = at(33823, 32773, -4);
const TARISU: Position = at(33798, 32860, -6);
const DHIRA: Position = at(33726, 32861, -7);
const DHIRA_APPROACH: Position = at(33726, 32860, -7);
const UDU: Position = at(33848, 32788, -2);
const LAGOON: Position = at(33901, 32839, -7);
const SOUTH_GARDEN: Position = at(33907, 32784, -7);
const NORTH_GARDEN: Position = at(33900, 32765, -7);
const VEIL: Position = at(33862, 32838, -7);
const REED: Position = at(33882, 32823, -7);
const REFINER: Position = at(33775, 32853, -7);
const REFINER_APPROACH: Position = at(33775, 32854, -7);
const CRATER_APPROACH: Position = at(33878, 32679, -7);
const SHARAI: Position = at(33875, 32661, -5);
const ROCKS: Position = at(33894, 32713, -7);
const ROCKS_APPROACH: Position = at(33893, 32713, -7);
const CITADEL_LANDING: Position = at(33894, 32713, -8);
const SHARD_APPROACH: Position = at(33882, 32669, -8);
const DOOR: Position = at(33899, 32666, -8);
const DOOR_APPROACH: Position = at(33899, 32667, -8);
const JAVALA: Position = at(33889, 32655, -8);
const LOWER_HALLS: Position = at(33897, 32664, -9);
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
pub(super) const ASTER_VARIANT: &str = "aster";
pub(super) const ASTER_APPROACH: Position = at(32946, 32679, -2);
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
    full: bool,
) -> TestResult<crate::map::boot::BundleWorld> {

    if start == MARAPUR_APPROACH {
        return super::qc_pinned_world::crop(native, start, &[MARAPUR_LANDING]);
    }
    if start == SECRET_APPROACH {
        let sector_sites = [
            SECRET_CHAMBERS[0].landing,
            SECRET_CHAMBERS[0].chest,
            SECRET_CHAMBERS[1].approach,
            SECRET_CHAMBERS[1].landing,
            SECRET_CHAMBERS[1].chest,
            SECRET_CHAMBERS[2].approach,
            SECRET_CHAMBERS[2].landing,
            SECRET_CHAMBERS[2].chest,
            at(33266, 31768, -10),
        ];
        return super::qc_pinned_world::crop(native, start, &sector_sites);
    }
    if start == WINTER_APPROACH {
        return super::qc_pinned_world::crop(
            native,
            start,
            &[at(32939, 32659, -8), at(32964, 32671, -6), at(32964, 32672, -7)],
        );
    }
    if start == ASTER_APPROACH {
        return super::qc_pinned_world::crop(
            native,
            start,
            &[at(32926, 32680, -7), at(32936, 32683, -4), at(32937, 32685, -5)],
        );
    }
    if start == TARUN_APPROACH {
        return super::qc_pinned_world::crop(native, start, &[ORNATE_CASE, GILMAK_APPROACH]);
    }
    let mut sites = vec![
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
    ];
    if full {
        sites.extend(super::magnolia_fixtures::ROUTE_SECTORS);
    }
    super::qc_pinned_world::crop(native, start, &sites)
}

pub(super) async fn quantity(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    item: u32,
) -> TestResult<i64> {
    quantity_for(h, owner, &id(41), item).await
}

pub(super) async fn quantity_for(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    character: &[u8; 16],
    item: u32,
) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(i.quantity),0)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.lifecycle=1 AND i.definition_production_key=$3",
    )
    .bind(character.as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?)
}

/// A Secret Agent tool jams in one of a hundred uses, drawn from its item and the command. Moves to
/// the next command in which `tool` works.
pub(super) async fn skip_tool_jam(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    tool: u32,
) -> TestResult {
    let items: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances
         WHERE lifecycle=1 AND definition_production_key=$1",
    )
    .bind(format!("oteryn:item.tibia.i{tool}"))
    .fetch_all(&h.pool)
    .await?;
    let items = items
        .iter()
        .map(|item| <[u8; 16]>::try_from(item.as_slice()))
        .collect::<Result<Vec<_>, _>>()?;
    let session = *admitted.game_session_id.as_bytes();
    use oteryn_protocol_oteryn::quest_log::{
        COMMAND_TYPE_QUEST_LOG_QUERY, QuestLogQuery, QuestLogView, decode_quest_log,
        encode_quest_log_query,
    };
    // Skipping an id locally would leave the Channel expecting the missing command
    // and refuse the next connection. Consume each such id with a read-only query.
    for _ in 0..1_000 {
        let next = admitted.continuity.next_command_id;
        if !items
            .iter()
            .any(|&item| oteryn_gameplay_items::secret_agent::jams(session, next, item))
        {
            return Ok(());
        }
        super::alawars_vault_journey_fixtures::wait_for_quest_log_query(admitted).await?;
        let query = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
        let reply = wire(owner, admitted, next, COMMAND_TYPE_QUEST_LOG_QUERY, query).await?;
        assert!(matches!(
            decode_quest_log(&reply).map_err(debug)?.view,
            Some(QuestLogView::List(_))
        ));
        assert_eq!(admitted.continuity.next_command_id, next + 1);
    }
    Err("a use without a jam".into())
}

async fn travel(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    destination: Position,
) -> TestResult {
    super::classic_quests_fixtures::travel(owner, admitted, destination)
        .await
        .map_err(|error| format!("Marapur journey travel to {destination:?}: {error}").into())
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

pub(super) async fn interact_from(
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
        oteryn_protocol_oteryn::npc_service::CAPABILITY_NPC_SERVICE_V1,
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

pub(super) async fn speak_quest_wire(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc_actor: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    phrases: &[&str],
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service::{
        COMMAND_TYPE_NPC_TALK_INTENT, NpcIntentDisposition, NpcTalkIntent,
        decode_npc_intent_result, encode_npc_talk_intent,
    };
    owner.clock_origin = owner.clock_origin.checked_sub(std::time::Duration::from_secs(2))
        .ok_or("quest dialogue clock")?;
    let first = admitted.continuity.next_command_id;
    let commands = phrases.iter().enumerate().map(|(index, phrase)| {
        let command_id = first.checked_add(u64::try_from(index)?).ok_or("quest dialogue command")?;
        let payload = encode_npc_talk_intent(&NpcTalkIntent {
            npc_actor,
            text: (*phrase).into(),
        }).map_err(debug)?;
        Ok((command_id, COMMAND_TYPE_NPC_TALK_INTENT, payload))
    }).collect::<TestResult<Vec<_>>>()?;
    let replies = super::quest_world_callbacks_fixtures::wire_commands(owner, admitted, commands).await?;
    for (phrase, reply) in phrases.iter().zip(replies) {
        assert_eq!(decode_npc_intent_result(&reply).map_err(debug)?, NpcIntentDisposition::Ok, "{phrase}");
    }
    Ok(())
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    carrying_level: u32,
    finish_escape: bool,
) -> TestResult {
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    let [saraki, sundara, tarisu, dhira, udu, sharai, javala, niral, nilavarna] =
        install_published(owner, admitted, CONTACTS, &npcs).await?;
    let actor = admitted.runtime_actor.ok_or("Marapur player")?;
    super::qengine_outfit_stories_fixtures::earn_level(
        owner,
        admitted,
        owner.character,
        carrying_level,
    )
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

    travel(owner, admitted, DHIRA_APPROACH).await?;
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
        skip_tool_jam(h, owner, admitted, KNIFE).await?;
        assert_eq!(
            interact(owner, admitted, KNIFE, plant, ordinal).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, sample).await?, 1);
        assert_eq!(
            interact_from(owner, admitted, sample, REFINER_APPROACH, REFINER, 2).await?,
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
    seal_moonsilver(owner, admitted, h).await?;
    if finish_escape {
        super::magnolia_fixtures::finish(owner, admitted, h, nilavarna).await?;
    }
    Ok(())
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
    skip_tool_jam(h, owner, admitted, KNIFE).await?;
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
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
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
    let collect_at = async |owner: &mut ComposedFreshAdmission<'_, '_, '_>,
                            admitted: &mut AdmittedSession,
                            minute: u64| {
        crate::gameplay_transport::quest_callbacks::threatened_dreams::LIGHT_TEST_TIME
            .scope(
                minute * crate::world_clock::TIBIAN_MINUTE_MS,
                interact_from(owner, admitted, EMPTY_FLASK, LAVA_APPROACH, LAVA_POOL, 0),
            )
            .await
    };
    assert_eq!(
        collect_at(owner, admitted, 0).await?,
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
        collect_at(owner, admitted, 6 * 60).await?,
        UseDisposition::Rejected,
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 1);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 0);
    assert_eq!(stage(h).await?, 14);
    assert_eq!(
        collect_at(owner, admitted, 18 * 60).await?,
        UseDisposition::Committed,
    );
    assert_eq!(quantity(h, owner, EMPTY_FLASK).await?, 0);
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 1);
    assert_eq!(stage(h).await?, 15);
    assert_eq!(
        collect_at(owner, admitted, 18 * 60).await?,
        UseDisposition::NothingToUse,
    );
    assert_eq!(quantity(h, owner, BLUE_LAVA).await?, 1);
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
    let premature_receipts: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts
         WHERE quest_key='oteryn:quest.within_the_tides_quest'",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(premature_receipts, 0);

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

/// The palace hunt begins after Gilmak's handoff. The three published rooms supply every kill.
type Hunt = (
    Position,
    StepDirection,
    Position,
    &'static [Position],
    &'static str,
    &'static str,
);

pub(super) async fn hunt_the_moonlight_aster(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    use crate::foundation::ExactActorRef;
    const QUEST: &str = "oteryn:quest.within_the_tides_quest";
    const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
    const ASTER_DOOR: Position = at(32947, 32679, -2);
    const ASTER_ROOM: Position = at(32948, 32679, -2);
    const ASTER_SPAWN: Position = at(32949, 32678, -2);
    const ASTER: &str = "oteryn:creature.the_moonlight_aster";
    const CAVES: [Hunt; 2] = [
        (
            at(32926, 32680, -7),
            StepDirection::East,
            at(32925, 32680, -7),
            &[at(32925, 32678, -7), at(32927, 32679, -7)],
            "oteryn:creature.vicious_lich",
            "aster-lich-defeated",
        ),
        (
            at(32936, 32683, -4),
            StepDirection::South,
            at(32937, 32685, -5),
            &[at(32934, 32686, -5), at(32937, 32686, -5)],
            "oteryn:creature.vile_destroyer",
            "aster-destroyer-defeated",
        ),
    ];

    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, owner.character, 250)
        .await?;
    let hash = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("pinned Within the Tides")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(STORY.into(), 4)],
        123,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&hash))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let actor = admitted.runtime_actor.ok_or("Asuri hunter")?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let creatures = |runtime: &crate::foundation::ChannelRuntimeV1,
                     species: &str,
                     cells: &[Position]|
     -> TestResult<Vec<ExactActorRef>> {
        Ok(runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .filter_map(|(candidate, position, session)| {
                (session.is_none()
                    && cells.iter().any(|&cell| local(cell) == position.position())
                    && runtime.matches_live_creature_identity(candidate, species.as_bytes()))
                .then_some(candidate)
            })
            .collect())
    };
    let count = |suffix: &str| {
        let key = format!("oteryn:quest-progress/authored/within-the-tides/{suffix}");
        async move {
            sqlx::query_scalar::<_,i64>("SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1), 0)")
                .bind(key).fetch_one(&h.pool).await
        }
    };
    travel(owner, admitted, ASTER_APPROACH).await?;
    let target = object_target(
        owner,
        TilePos {
            x: ASTER_DOOR.x,
            y: ASTER_DOOR.y,
            floor: ASTER_DOOR.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &target).await?,
        UseDisposition::Rejected
    );
    {
        let runtime = owner.runtime.lock().await;
        assert!(creatures(&runtime, ASTER, &[ASTER_SPAWN])?.is_empty());
    }

    for (index, (from, direction, landing, spawns, species, storage)) in
        CAVES.into_iter().enumerate()
    {
        travel(owner, admitted, from).await?;
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
        let roster = {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(landing)
            );
            creatures(&runtime, species, spawns)?
        };
        assert_eq!(roster.len(), 2);
        for (member, target) in roster.into_iter().enumerate() {
            let command = 9120 + u64::try_from(index * 2 + member)?;
            super::questpc7_native_deaths_fixtures::lethal_creature(
                owner, admitted, target, command, species,
            )
            .await?;
            assert_eq!(count(storage).await?, i64::try_from(member + 1)?);
        }
        travel(owner, admitted, ASTER_APPROACH).await?;
        let command = admitted.continuity.next_command_id;
        let verdict = use_target(owner, admitted, command, &target).await?;
        if index == 0 {
            assert_eq!(
                verdict,
                UseDisposition::Rejected,
                "the two liches cannot replace the destroyers"
            );
        } else {
            assert_eq!(verdict, UseDisposition::Committed);
        }
    }
    let aster = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(ASTER_ROOM)
        );
        let [boss] = creatures(&runtime, ASTER, &[ASTER_SPAWN])?
            .try_into()
            .map_err(|_: Vec<_>| "exact Moonlight Aster actor")?;
        boss
    };
    super::questpc7_native_deaths_fixtures::lethal_creature(owner, admitted, aster, 9124, ASTER)
        .await?;
    assert_eq!(count("aster-won").await?, 1);
    assert_eq!(count("aster-lich-defeated").await?, 0);
    assert_eq!(count("aster-destroyer-defeated").await?, 0);
    assert!(count("aster-defeated-at").await? > 0);
    assert_eq!(corpse_item_quantity(h, 38633, 21988).await?, 1);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "The Moonlight Aster",
        true,
    )
    .await?;
    assert!(journal.contains("Peacock Feather"), "{journal}");
    Ok(())
}

pub(super) const MARAPUR_VARIANT: &str = "marapur";
pub(super) const MARAPUR_APPROACH: Position = at(33036, 32738, -2);
const MARAPUR_LANDING: Position = at(33842, 32853, -7);

/// Read the live native inventory handles before sending USE with both selected operands.
async fn combine_palace_relics(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    source_id: u32,
    target_id: u32,
) -> TestResult<UseDisposition> {
    use crate::foundation::{MessageType, decode_wire_envelope};
    use crate::gameplay_transport::connection::ConnectionEnd;
    use oteryn_protocol_oteryn::{
        ClientCommandValue, decode_command_result, decode_snapshot_chunk, encode_client_command,
        item_view,
    };
    use tokio::io::AsyncWriteExt;

    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|native| native.item_index())
        .ok_or("Asuri inventory definitions")?;
    let definition = |source_id| {
        index
            .definition_ref(
                "Item",
                &format!("oteryn:item.tibia.i{source_id}"),
                "definition-r1",
            )
            .ok_or("Asuri relic definition")
    };
    let source = definition(source_id)?;
    let target = definition(target_id)?;
    let current = *admitted;
    let command = admitted.continuity.next_command_id;
    let (mut server, mut client) = tokio::io::duplex(1 << 20);
    let client_task = Box::pin(async move {
        let read_inventory = async {
            let mut inventory = None;
            loop {
                let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
                let frame = decode_wire_envelope(&bytes).map_err(debug)?;
                if frame.message_type() == MessageType::SnapshotChunk {
                    for domain in decode_snapshot_chunk(frame.payload()).map_err(debug)?.1 {
                        if domain.domain_id == item_view::STATE_DOMAIN_CHARACTER_INVENTORY {
                            inventory = Some(
                                item_view::decode_character_inventory(domain.payload)
                                    .map_err(debug)?,
                            );
                        }
                    }
                }
                if frame.message_type() == MessageType::SnapshotCommit {
                    break;
                }
            }
            inventory.ok_or_else(|| "Asuri inventory snapshot".into())
        };
        let result: TestResult<item_view::CharacterInventory> = read_inventory.await;
        let inventory = result?;
        let handle = |definition| {
            inventory
                .entries
                .iter()
                .find(|entry| entry.item_definition_ref == definition)
                .map(|entry| entry.handle)
                .ok_or("Asuri relic handle")
        };
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(handle(source)?),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Item(handle(target)?)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let command_frame = encode_client_command(
            current.continuity.connection_generation,
            &ClientCommandValue {
                command_id: command,
                command_type: COMMAND_TYPE_USE_INTENT,
                payload: &payload,
            },
        )
        .map_err(debug)?;
        client
            .write_u32(u32::try_from(command_frame.len())?)
            .await?;
        client.write_all(&command_frame).await?;
        loop {
            let bytes = super::item_look_fixtures::read_frame(&mut client).await?;
            let frame = decode_wire_envelope(&bytes).map_err(debug)?;
            if frame.message_type() == MessageType::CommandResult {
                let reply = decode_command_result(frame.payload()).map_err(debug)?;
                assert_eq!(reply.command_id, command);
                client.shutdown().await?;
                return decode_use_result(reply.payload).map_err(debug);
            }
        }
    });
    let server_task =
        super::quest_world_callbacks_fixtures::boxed_quest_connection(&mut server, current, owner);
    let (end, result) = tokio::time::timeout(std::time::Duration::from_secs(20), async {
        tokio::join!(server_task, client_task)
    })
    .await?;
    match end {
        ConnectionEnd::AdmittedThenDisconnected(next)
        | ConnectionEnd::AdmittedThenClosed(next, _) => *admitted = next,
        _ => return Err("Asuri USE disconnected outside admission".into()),
    }
    result
}

pub(super) async fn assemble_the_asuri_talisman_and_enter_marapur(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    const QUEST: &str = "oteryn:quest.within_the_tides_quest";
    const TRACK: &str = "oteryn:quest-progress/authored/within-the-tides/story";
    const SILVER: u32 = 38649;
    const GOLD: u32 = 38650;
    const BRONZE: u32 = 38651;
    const JOINED: u32 = 38843;
    const TALISMAN: u32 = 38844;

    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let catalogue = owner
        .quest_catalogue
        .as_ref()
        .ok_or("Asuri quest catalogue")?;
    let hash = catalogue
        .definition_hash(QUEST)
        .ok_or("Within the Tides definition")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(TRACK.into(), 4)],
        124,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&hash))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let actor = admitted.runtime_actor.ok_or("Marapur traveller")?;
    macro_rules! position {
        () => {
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position()
        };
    }
    let story = || {
        sqlx::query_scalar::<_, i64>(
            "SELECT value FROM game_character_quest_tracks WHERE track_key=$1",
        )
        .bind(TRACK)
        .fetch_one(&h.pool)
    };

    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_eq!(position!(), local(MARAPUR_APPROACH));
    assert_eq!(story().await?, 4);

    for (ordinal, id) in [(801, SILVER), (802, GOLD), (803, BRONZE)] {
        let fence = owner
            .current_quest_fence(admitted.game_session_id)
            .await
            .map_err(|()| "relic item fence")?
            .ok_or("relic item fence")?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: MARAPUR_APPROACH,
                count: 1,
                item: format!("oteryn:item.tibia.i{id}"),
            },
            ordinal,
            true,
        )
        .await?;
    }
    let failed = Box::pin(combine_palace_relics(owner, admitted, SILVER, BRONZE)).await?;
    assert_eq!(
        failed,
        UseDisposition::NothingToUse,
        "Silver and Bronze do not form the first pair"
    );
    for item in [SILVER, GOLD, BRONZE] {
        assert_eq!(quantity(h, owner, item).await?, 1);
    }
    assert_eq!(
        Box::pin(combine_palace_relics(owner, admitted, SILVER, GOLD)).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, JOINED).await?, 1);
    assert_eq!(quantity(h, owner, SILVER).await?, 0);
    assert_eq!(quantity(h, owner, GOLD).await?, 0);
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_eq!(position!(), local(MARAPUR_APPROACH));
    assert_eq!(story().await?, 4);

    assert_eq!(
        Box::pin(combine_palace_relics(owner, admitted, BRONZE, JOINED)).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, BRONZE).await?, 0);
    assert_eq!(quantity(h, owner, JOINED).await?, 0);
    assert_eq!(quantity(h, owner, TALISMAN).await?, 1);
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_eq!(position!(), local(MARAPUR_LANDING));
    assert_eq!(story().await?, 5);
    assert_eq!(quantity(h, owner, TALISMAN).await?, 1);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Of Feathers and Flowers",
        true,
    )
    .await?;
    assert!(journal.contains("reached Marapur"), "{journal}");
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_eq!(position!(), local(MARAPUR_APPROACH));
    assert_eq!(story().await?, 5);
    Ok(())
}

pub(super) const COASTAL_VARIANT: &str = "coastal";
pub(super) const COASTAL_TIMIRA_VARIANT: &str = "coastal-timira";
pub(super) const COASTAL_APPROACH: Position = at(33729, 32823, -6);
const REEF_APPROACH: Position = at(33743, 32779, -7);
const REEF_LANDING: Position = at(33742, 32775, -8);
const REEF_GEYSER: Position = at(33739, 32779, -8);
const REEF_SURFACE: Position = at(33739, 32780, -7);

pub(super) fn coastal_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
    finish_timira: bool,
) -> TestResult<crate::map::boot::BundleWorld> {
    let mut sites = vec![DHIRA, at(33637, 32732, -7), REFINER_APPROACH, REEF_APPROACH, REEF_LANDING];
    if finish_timira {
        sites.extend(super::timira_fixtures::SECTORS);
    }
    super::qc_pinned_world::crop(native, start, &sites)
}

/// The actual plants and laboratory consume the player's selected ingredients in order.
pub(super) async fn brew_the_beaver_cure(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    finish_timira: bool,
) -> TestResult {
    const QUEST: &str = "oteryn:quest.within_the_tides_quest";
    const ROOT: &str = "oteryn:quest-progress/authored/within-the-tides/";
    const MINT: u32 = 39132;
    const CORAL: u32 = 39406;
    const POWDER: u32 = 39397;
    const CURE: u32 = 39398;
    const MINT_PLANT: Position = at(33637, 32732, -7);
    const MINT_APPROACH: Position = at(33637, 32731, -7);
    const MORTAR: Position = at(33768, 32854, -7);
    const MORTAR_APPROACH: Position = at(33769, 32855, -7);

    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let catalogue = owner
        .quest_catalogue
        .as_ref()
        .ok_or("Within the Tides catalogue")?;
    let pin = catalogue
        .definition_hash(QUEST)
        .ok_or("Within the Tides definition")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(format!("{ROOT}story"), 5)],
        125,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    let (bundle, _) = super::qc_pinned_world::artifact()?;
    let npc_defs = oteryn_world_bundle::bundle::visit(&bundle, |_, _| Ok(()))?.npcs;
    let [nilavarna, dhira] = install_published(
        owner,
        admitted,
        ["oteryn:npc.nilavarna", "oteryn:npc.dhira"],
        &npc_defs,
    )
    .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let track =
        |suffix: &str| {
            sqlx::query_scalar::<_, i64>(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1),0)",
    ).bind(format!("{ROOT}{suffix}")).fetch_one(&h.pool)
        };
    travel(owner, admitted, COASTAL_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "hi").await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "mission").await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "yes").await?;
    assert_eq!(track("coastal-referral").await?, 1);
    travel(owner, admitted, DHIRA_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, dhira, command, "hi").await?;
    let command = admitted.continuity.next_command_id;
    let lines = talk_expecting(
        owner,
        admitted,
        dhira,
        command,
        "mission",
        NpcIntentDisposition::Ok,
    )
    .await?;
    assert!(
        lines.iter().any(|line| line.contains("Moon Mint")),
        "{lines:?}"
    );
    assert_eq!(track("story").await?, 6);

    travel(owner, admitted, MINT_APPROACH).await?;
    let plant = object_target(
        owner,
        TilePos {
            x: MINT_PLANT.x,
            y: MINT_PLANT.y,
            floor: MINT_PLANT.floor,
        },
        2,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &plant).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, MINT).await?, 1);
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &plant).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, MINT).await?, 1);

    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    equip_reef_helmet_and_dive(owner, admitted, h).await?;
    loot_foam_stalker_coral(owner, admitted, h).await?;
    assert_eq!(quantity(h, owner, CORAL).await?, 1);
    assert_eq!(track("reef-defeated").await?, 0);
    surface_from_reef(owner, admitted).await?;
    assert_eq!(
        interact_from(owner, admitted, CORAL, MORTAR_APPROACH, MORTAR, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, CORAL).await?, 0);
    assert_eq!(quantity(h, owner, POWDER).await?, 1);
    assert_eq!(
        interact_from(owner, admitted, POWDER, REFINER_APPROACH, REFINER, 2).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, POWDER).await?, 1);
    assert_eq!(quantity(h, owner, CURE).await?, 0);
    assert_eq!(track("coastal-cure-brewed").await?, 0);
    assert_eq!(
        interact_from(owner, admitted, MINT, REFINER_APPROACH, REFINER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, MINT).await?, 0);
    assert_eq!(track("coastal-mint-in-refiner").await?, 1);
    assert_eq!(
        interact_from(owner, admitted, POWDER, REFINER_APPROACH, REFINER, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, POWDER).await?, 0);
    assert_eq!(quantity(h, owner, CURE).await?, 1);
    assert_eq!(track("coastal-cure-brewed").await?, 1);
    travel(owner, admitted, DHIRA_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, dhira, command, "hi").await?;
    let command = admitted.continuity.next_command_id;
    let response = talk_expecting(
        owner,
        admitted,
        dhira,
        command,
        "mission",
        NpcIntentDisposition::Ok,
    )
    .await?;
    assert!(
        response.iter().any(|line| line.contains("elixir")),
        "{response:?}"
    );
    assert_eq!(track("story").await?, 7);
    assert_eq!(quantity(h, owner, CURE).await?, 0);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Coastal Concerns",
        false,
    )
    .await?;
    assert!(journal.contains("Giant Beavers"), "{journal}");
    travel(owner, admitted, COASTAL_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "hi").await?;
    let command = admitted.continuity.next_command_id;
    talk(owner, admitted, nilavarna, command, "mission").await?;
    assert_eq!(track("story").await?, 8);
    dive_with_equipped_reef_helmet(owner, admitted).await?;
    hunt_the_reef(owner, admitted, h).await?;
    surface_from_reef(owner, admitted).await?;
    travel(owner, admitted, COASTAL_APPROACH).await?;
    for keyword in ["hi", "mission", "yes"] {
        let command = admitted.continuity.next_command_id;
        talk(owner, admitted, nilavarna, command, keyword).await?;
    }
    assert_eq!(track("story").await?, 9);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Coastal Concerns",
        true,
    )
    .await?;
    assert!(journal.contains("Timira"), "{journal}");
    let next = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "Timira the Many-Headed",
        false,
    )
    .await?;
    assert!(next.contains("sparkling water"), "{next}");
    if finish_timira {
        super::timira_fixtures::continue_after_reef_hunt(owner, admitted, h, nilavarna).await?;
    }
    Ok(())
}

async fn equip_reef_helmet_and_dive(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    use oteryn_protocol_oteryn::world_spatial::{
        COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDisposition, decode_step_result, encode_step_intent,
    };

    async fn reject_unprotected_dive(
        owner: &mut ComposedFreshAdmission<'_, '_, '_>,
        admitted: &mut AdmittedSession,
    ) -> TestResult {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("reef approach clock")?;
        let command = admitted.continuity.next_command_id;
        let reply = wire(
            owner,
            admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(StepDirection::North),
        )
        .await?;
        // The refused StepIn enters the vortex and returns to fromPosition in the same STEP.
        assert_eq!(
            decode_step_result(&reply).map_err(debug)?,
            StepDisposition::Moved
        );
        Ok(())
    }

    travel(owner, admitted, REEF_APPROACH).await?;
    reject_unprotected_dive(owner, admitted).await?;
    assert_eq!(reef_player_position(owner, admitted).await?, local(REEF_APPROACH));
    grant_diving_helmet(owner, admitted, REEF_APPROACH, 807).await?;
    reject_unprotected_dive(owner, admitted).await?;
    assert_eq!(
        reef_player_position(owner, admitted).await?,
        local(REEF_APPROACH),
        "the backpack does not admit a dive"
    );
    equip_diving_helmet(owner, admitted, h, 3543).await?;
    dive_with_equipped_reef_helmet(owner, admitted).await
}

pub(super) async fn grant_diving_helmet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
    occurrence: u64,
) -> TestResult {
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
        .await
        .map_err(|error| format!("diving helmet fence: {error}"))?;
    input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: at,
            count: 1,
            item: "oteryn:item.tibia.i5460".into(),
        },
        occurrence,
        true,
    )
    .await?;
    Ok(())
}

pub(super) async fn equip_diving_helmet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
    command_id: u64,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::gameplay_transport::item_move::{EquipmentMove, EquipmentMoveResult};
    use crate::gameplay_transport::item_view::ItemKey;
    use oteryn_protocol_oteryn::item_view::EquipmentSlot;

    let helmet: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_item_instances WHERE definition_production_key='oteryn:item.tibia.i5460' AND lifecycle=1",
    ).fetch_one(&h.pool).await?;
    let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
        .await
        .map_err(|error| format!("head equipment fence: {error}"))?;
    let equipped = crate::gameplay_transport::equipment_move::move_equipment(
        owner,
        admitted.runtime_actor.ok_or("reef diver")?,
        UseCommand {
            game_session_id: admitted.game_session_id,
            command_id,
            item_fence: Some(fence.item_fence()),
        },
        EquipmentMove::Equip {
            item: ItemKey::Instance(helmet.try_into().map_err(|_| "diving helmet instance")?),
            to: EquipmentSlot::Head,
        },
    )
    .await;
    assert!(matches!(equipped, EquipmentMoveResult::Committed));
    Ok(())
}

async fn reef_player_position(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<crate::foundation::MovementLocalPosition> {
    owner
        .runtime
        .lock()
        .await
        .read_actor_position(admitted.runtime_actor.ok_or("reef diver")?)
        .map(|snapshot| snapshot.position())
        .map_err(debug)
}

async fn dive_with_equipped_reef_helmet(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;

    travel(owner, admitted, REEF_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    step(owner, admitted, command, StepDirection::North).await?;
    assert_eq!(reef_player_position(owner, admitted).await?, local(REEF_LANDING));
    Ok(())
}

const FOAM_STALKER: &str = "oteryn:creature.foam_stalker";

async fn defeat_native_reef_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    species: &str,
    occurrence: u64,
) -> TestResult<[u8; 16]> {
    use super::quest_world_callbacks_fixtures::local;
    use super::questpc7_native_deaths_fixtures::lethal_creature;

    let victim = {
        let mut runtime = owner.runtime.lock().await;
        let hp = runtime.companion_policy(species).map_err(debug)?.maximum_health;
        let victim = runtime
            .admit_encounter_actor(species, hp, local(at(33741, 32775, -8)))
            .map_err(debug)?;
        runtime.install_creature_policy(victim, species).map_err(debug)?;
        victim
    };
    lethal_creature(owner, admitted, victim, occurrence, species).await?;
    let mut runtime = owner.runtime.lock().await;
    let corpse = runtime.visible_corpses().into_iter()
        .find(|corpse| corpse.identity == victim.corpse_identity())
        .ok_or("the native reef creature's settled corpse")?;
    runtime.remove_encounter_actor(victim).map_err(debug)?;
    Ok(corpse.item.item_instance_id)
}

async fn loot_foam_stalker_coral(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    use crate::gameplay_transport::connection::UseCommand;
    use crate::durability::item_loop_move::QuickLootInput;
    use crate::foundation::CommandStatus;
    use oteryn_protocol_oteryn::quick_loot::{
        QuickLootAction, QuickLootItemResult, QuickLootRequest, decode_quick_loot_result,
    };

    // Follow the native loot table. A Foam Stalker need not drop a branch on every kill.
    for occurrence in 91_000..91_032 {
        defeat_native_reef_creature(owner, admitted, FOAM_STALKER, occurrence).await?;
        let drop: Option<(sqlx::types::Uuid, sqlx::types::Uuid)> = sqlx::query_as(
            "SELECT item_instance_id, parent_item_instance_id
             FROM game_item_corpse_container_entries JOIN game_item_instances USING(item_instance_id)
             WHERE definition_production_key='oteryn:item.tibia.i39406' AND lifecycle=1 LIMIT 1",
        )
        .fetch_optional(&h.pool)
        .await?;
        let Some((coral, corpse)) = drop else {
            continue;
        };
        let fence = super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
            .await
            .map_err(|error| format!("reef loot fence: {error}"))?;
        let (status, response) = owner
            .execute_quick_loot(
                *admitted,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 91_100,
                    item_fence: Some(fence.item_fence()),
                },
                QuickLootInput::Legacy(QuickLootRequest {
                    action: QuickLootAction::Click,
                    corpse: Some(*corpse.as_bytes()),
                    category: None,
                    recipient: None,
                    recipient_id: None,
                    fallback_to_main: false,
                    filter_mode: None,
                    filter_definition_ref: None,
                }),
            )
            .await
            .ok_or("native Coral Branch loot response")?;
        assert_eq!(status, CommandStatus::Accepted);
        assert!(
            decode_quick_loot_result(&response).map_err(debug)?.items.contains(
                &QuickLootItemResult { item: *coral.as_bytes(), accepted: true }
            )
        );
        return Ok(());
    }
    Err("the native Foam Stalker loot table failed to produce a Coral Branch in 32 kills".into())
}

async fn hunt_the_reef(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    h: &Harness,
) -> TestResult {
    // Let the actual corpse timer reclaim batches during the accelerated hunt.
    let mut corpses = Vec::with_capacity(16);
    for kill in 0..=300 {
        let species = if kill % 2 == 0 {
            FOAM_STALKER
        } else {
            "oteryn:creature.two_headed_turtle"
        };
        corpses.push(defeat_native_reef_creature(
            owner, admitted, species, 92_000 + u64::try_from(kill)?,
        ).await?);
        if corpses.len() == 16 || kill == 300 {
            super::corpse_decay_fixtures::retire_hunted_corpses(owner, h, &corpses).await?;
            corpses.clear();
        }
        if matches!(kill, 0 | 1 | 298 | 299 | 300) {
            let count: i64 = sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key='oteryn:quest-progress/authored/within-the-tides/reef-defeated'")
                .fetch_one(&h.pool).await?;
            assert_eq!(count, i64::from((kill + 1).min(300)));
        }
    }
    Ok(())
}

async fn surface_from_reef(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;

    travel(owner, admitted, at(33740, 32779, -8)).await?;
    let geyser = object_target(
        owner,
        TilePos {
            x: REEF_GEYSER.x,
            y: REEF_GEYSER.y,
            floor: REEF_GEYSER.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &geyser).await?,
        UseDisposition::Committed
    );
    assert_eq!(reef_player_position(owner, admitted).await?, local(REEF_SURFACE));
    Ok(())
}

pub(super) const SECRET_VARIANT: &str = "secret-chambers";
pub(super) const SECRET_APPROACH: Position = at(33279, 32784, -7);

struct SecretChamber {
    flower: Position,
    appearance: u16,
    feather: u32,
    approach: Position,
    landing: Position,
    door: Position,
    chest: Position,
    prize: u32,
}

const SECRET_CHAMBERS: [SecretChamber; 3] = [
    SecretChamber {
        flower: at(33279, 32785, -7),
        appearance: 38644,
        feather: 38634,
        approach: SECRET_APPROACH,
        landing: at(33279, 32785, -8),
        door: at(33282, 32787, -8),
        chest: at(33287, 32785, -8),
        prize: 38649,
    },
    SecretChamber {
        flower: at(32082, 31527, -7),
        appearance: 38648,
        feather: 38635,
        approach: at(32082, 31526, -7),
        landing: at(32082, 31527, -8),
        door: at(32080, 31527, -8),
        chest: at(32076, 31524, -8),
        prize: 38650,
    },
    SecretChamber {
        flower: at(33262, 31735, -10),
        appearance: 38850,
        feather: 38633,
        approach: at(33262, 31734, -10),
        landing: at(33268, 31733, -11),
        door: at(33267, 31732, -11),
        chest: at(33262, 31726, -11),
        prize: 38934,
    },
];

pub(super) async fn uncover_three_secret_chambers(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    use crate::gameplay_transport::world_respawns::secret_chamber_blooms;
    const QUEST: &str = "oteryn:quest.within_the_tides_quest";
    const STORY: &str = "oteryn:quest-progress/authored/within-the-tides/story";
    let source_pos = |pos: Position| TilePos {
        x: pos.x,
        y: pos.y,
        floor: pos.floor,
    };
    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    let pin = owner
        .quest_catalogue
        .as_ref()
        .and_then(|cat| cat.definition_hash(QUEST))
        .ok_or("Within the Tides definition")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(STORY.into(), 4)],
        127,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&pin))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let actor = admitted.runtime_actor.ok_or("secret chamber explorer")?;
    let coffin = object_target(owner, source_pos(at(33266, 31768, -10)), 2)?;
    travel(owner, admitted, at(33265, 31768, -10)).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &coffin).await?,
        UseDisposition::Rejected
    );
    for (index, chamber) in SECRET_CHAMBERS.iter().enumerate() {
        travel(owner, admitted, chamber.approach).await?;
        let map = owner.bundle_map().ok_or("secret chambers World")?;
        secret_chamber_blooms::sync(map, Some(8000));
        assert_eq!(
            use_secret_bloom(owner, admitted, chamber).await?,
            UseDisposition::Rejected
        );
        let fence =
            super::death_ml_loss_composed_fixtures::current_fence(owner, admitted.game_session_id)
                .await?;
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: chamber.approach,
                item: format!("oteryn:item.tibia.i{}", chamber.feather),
                count: 1,
            },
            820 + u64::try_from(index)?,
            true,
        )
        .await?;
        assert_eq!(
            use_secret_bloom(owner, admitted, chamber).await?,
            UseDisposition::Committed
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(chamber.landing)
        );
        assert_eq!(quantity(h, owner, chamber.feather).await?, 1);
        if index == 0 {
            travel(owner, admitted, at(33281, 32787, -8)).await?;
        } else if index == 1 {
            travel(owner, admitted, at(32081, 31527, -8)).await?;
        }
        let door = object_target(owner, source_pos(chamber.door), 1)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &door).await?,
            UseDisposition::Committed
        );
        travel(
            owner,
            admitted,
            at(chamber.chest.x - 1, chamber.chest.y, chamber.chest.floor),
        )
        .await?;
        let chest = object_target(owner, source_pos(chamber.chest), 1)?;
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            use_target(owner, admitted, command, &chest).await?,
            UseDisposition::Committed
        );
        assert_eq!(quantity(h, owner, chamber.prize).await?, 1);
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(chamber.approach)
        );
    }
    travel(owner, admitted, at(33265, 31768, -10)).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &coffin).await?,
        UseDisposition::Committed
    );
    assert_eq!(quantity(h, owner, 38651).await?, 1);
    let coffin = object_target(owner, source_pos(at(33266, 31768, -10)), 2)?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &coffin).await?,
        UseDisposition::Rejected
    );
    assert_eq!(quantity(h, owner, 38651).await?, 1);
    Ok(())
}

async fn use_secret_bloom(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    chamber: &SecretChamber,
) -> TestResult<UseDisposition> {
    // The previous USE holds the item cooldown, as in `use_target`.
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("secret bloom clock")?;
    let command = admitted.continuity.next_command_id;
    let at = chamber.flower;
    let (reply, _) = super::pressure_plate_sewer_fixtures::use_visible_map_item(
        owner,
        admitted,
        command,
        TilePos {
            x: at.x,
            y: at.y,
            floor: at.floor,
        },
        chamber.appearance,
        true,
    )
    .await?;
    decode_use_result(&reply).map_err(debug)
}

async fn corpse_item_quantity(h: &Harness, drop: u32, body: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(loot.quantity), 0)::bigint
         FROM game_item_corpse_container_entries entry
         JOIN game_item_instances loot USING(item_instance_id)
         JOIN game_item_instances corpse ON corpse.item_instance_id=entry.parent_item_instance_id
         JOIN game_item_mint_receipts receipt ON receipt.item_instance_id=corpse.item_instance_id
         WHERE loot.definition_production_key=$1 AND loot.lifecycle=1
           AND corpse.definition_production_key=$2 AND receipt.loot_purpose_key='CORPSE_MATERIALIZATION'",
    )
    .bind(format!("oteryn:item.tibia.i{drop}"))
    .bind(format!("oteryn:item.tibia.i{body}"))
    .fetch_one(&h.pool)
    .await?)
}

/// The Winter Bloom admits one player for ten minutes after the two distinct hunts.
pub(super) async fn hunt_the_winter_bloom(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::quest_world_callbacks_fixtures::local;
    const QUEST: &str = "oteryn:quest.within_the_tides_quest";
    const QUEST_TRACK: &str = "oteryn:quest-progress/authored/within-the-tides/story";
    const DOOR: Position = at(32925, 32660, -8);
    const BLOOM_LANDING: Position = at(32924, 32660, -8);
    const BLOOM_SPAWN: Position = at(32920, 32660, -8);
    const BLOOM: &str = "oteryn:creature.the_winter_bloom";
    const HUNTS: [Hunt; 2] = [
        (
            at(32939, 32659, -8),
            StepDirection::South,
            at(32942, 32660, -8),
            &[at(32944, 32660, -8)],
            "oteryn:creature.solitary_frost_dragon",
            "winter-dragon-defeated",
        ),
        (
            at(32963, 32671, -6),
            StepDirection::East,
            at(32964, 32672, -7),
            &[at(32961, 32672, -7), at(32964, 32673, -7)],
            "oteryn:creature.greater_energy_elemental",
            "winter-energy-defeated",
        ),
    ];

    super::fresh_session_fixtures::publish_open_world_policy(h).await?;
    enable_native_views(owner, admitted)?;
    super::qengine_outfit_stories_fixtures::earn_level(owner, admitted, owner.character, 250)
        .await?;
    let hash = owner
        .quest_catalogue
        .as_ref()
        .and_then(|catalogue| catalogue.definition_hash(QUEST))
        .ok_or("pinned Within the Tides")?;
    super::qengine_outfit_stories_fixtures::seed_quest_prerequisites(
        h,
        owner,
        admitted,
        &[(QUEST_TRACK.into(), 4)],
        126,
    )
    .await?;
    super::qc_pinned_world::seed_unfinished_state(h, QUEST, &oteryn_world_bundle::npc::hex(&hash))
        .await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    let actor = admitted.runtime_actor.ok_or("Winter Bloom hunter")?;
    let count = |suffix: &str| {
        sqlx::query_scalar::<_, i64>(
        "SELECT coalesce((SELECT value FROM game_character_quest_tracks WHERE track_key=$1), 0)"
    ).bind(format!("oteryn:quest-progress/authored/within-the-tides/{suffix}")).fetch_one(&h.pool)
    };

    let door = object_target(
        owner,
        TilePos {
            x: DOOR.x,
            y: DOOR.y,
            floor: DOOR.floor,
        },
        1,
    )?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &door).await?,
        UseDisposition::Rejected
    );
    for (origin, direction, landing, spawns, species, counter) in HUNTS {
        travel(owner, admitted, origin).await?;
        let command = admitted.continuity.next_command_id;
        step(owner, admitted, command, direction).await?;
        let roster = {
            let runtime = owner.runtime.lock().await;
            assert_eq!(
                runtime
                    .read_actor_position(actor)
                    .map_err(debug)?
                    .position(),
                local(landing)
            );
            let census = runtime.positioned_melee_census().map_err(debug)?;
            census
                .into_iter()
                .filter_map(|(candidate, covered, session)| {
                    (session.is_none()
                        && spawns.iter().any(|pos| local(*pos) == covered.position())
                        && runtime.matches_live_creature_identity(candidate, species.as_bytes()))
                    .then_some(candidate)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(roster.len(), spawns.len());
        for (index, defender) in roster.into_iter().enumerate() {
            let command = admitted.continuity.next_command_id + 100 + u64::try_from(index)?;
            super::questpc7_native_deaths_fixtures::lethal_creature(
                owner, admitted, defender, command, species,
            )
            .await?;
            let tally = i64::try_from(index + 1)?;
            assert_eq!(count(counter).await?, tally);
            if species == "oteryn:creature.solitary_frost_dragon" {
                travel(owner, admitted, WINTER_APPROACH).await?;
                let command = admitted.continuity.next_command_id;
                assert_eq!(
                    use_target(owner, admitted, command, &door).await?,
                    UseDisposition::Rejected
                );
            }
        }
    }
    travel(owner, admitted, WINTER_APPROACH).await?;
    let command = admitted.continuity.next_command_id;
    assert_eq!(
        use_target(owner, admitted, command, &door).await?,
        UseDisposition::Committed
    );
    let bloom = {
        let runtime = owner.runtime.lock().await;
        assert_eq!(
            runtime
                .read_actor_position(actor)
                .map_err(debug)?
                .position(),
            local(BLOOM_LANDING)
        );
        runtime
            .positioned_melee_census()
            .map_err(debug)?
            .into_iter()
            .find_map(|(candidate, at, _)| {
                (at.position() == local(BLOOM_SPAWN)
                    && runtime.matches_live_creature_identity(candidate, BLOOM.as_bytes()))
                .then_some(candidate)
            })
            .ok_or("Winter Bloom encounter actor")?
    };
    let command = admitted.continuity.next_command_id + 200;
    super::questpc7_native_deaths_fixtures::lethal_creature(owner, admitted, bloom, command, BLOOM)
        .await?;
    assert_eq!(count("winter-won").await?, 1);
    assert_eq!(count("winter-dragon-defeated").await?, 0);
    assert_eq!(count("winter-energy-defeated").await?, 0);
    assert_eq!(corpse_item_quantity(h, 38635, 28807).await?, 1);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "Within the Tides Quest",
        "The Winter Bloom",
        true,
    )
    .await?;
    assert!(journal.contains("Swan Feather"), "{journal}");
    Ok(())
}

pub(super) const WINTER_VARIANT: &str = "winter";
pub(super) const WINTER_APPROACH: Position = at(32926, 32660, -8);
