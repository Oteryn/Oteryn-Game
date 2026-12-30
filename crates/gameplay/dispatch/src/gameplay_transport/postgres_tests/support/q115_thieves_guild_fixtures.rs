use super::fixture::{Harness, debug};
use super::quest_world_callbacks_fixtures::input_item;
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::map::{overlay::TilePos, view::MapFacts};
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Offering};

pub(super) async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    mut admitted: AdmittedSession,
    callback: &Callback,
    target: WorldObjectTarget,
    stage: i64,
    main_era_save: bool,
) -> TestResult {
    let native = callback.selector.native.as_ref().ok_or("Cathedral wall")?;
    let position = native.position;
    let tile = TilePos {
        x: position.x,
        y: position.y,
        floor: position.floor,
    };
    let effect = callback
        .effects
        .timed_item_placement
        .ok_or("wall note effect")?;
    let input = callback.item_on_target.as_ref().ok_or("carried note")?;
    let track = callback.storage.first().ok_or("Mission 08")?;
    let fence = admitted.item_fence.ok_or("item fence")?;
    owner
        .runtime
        .lock()
        .await
        .bind_attacker_lease(
            admitted.runtime_actor.ok_or("actor")?,
            admitted.game_session_id,
            crate::foundation::CharacterLease::new(
                crate::foundation::CharacterId::decode(fence.character_id.as_bytes())
                    .map_err(debug)?,
                fence.character_lease_generation,
            )
            .map_err(debug)?,
        )
        .map_err(debug)?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    // The wall note owns Mission 08, so arrange its save directly, as the
    // Postman mailbox fixture does. The USE below earns its own fenced receipt.
    let catalogue = owner
        .quest_catalogue
        .as_ref()
        .ok_or("Thieves Guild catalogue")?;
    let definition = catalogue
        .definition_hash(&callback.quest)
        .ok_or("Thieves Guild definition")?;
    let (revision, definition) = if main_era_save {
        // The published main definition at 888210d08 predates the wall note.
        let main_definition = [
            0x11, 0xc7, 0xdc, 0x44, 0xcf, 0x1e, 0x00, 0xcc, 0xd7, 0xe4, 0x07, 0x3c, 0x3c, 0xc9,
            0x33, 0xf8, 0xde, 0x33, 0x98, 0x5b, 0x56, 0x37, 0x95, 0x9e, 0x18, 0xfd, 0x93, 0xf0,
            0x76, 0xab, 0x4e, 0xac,
        ];
        assert_ne!(definition.as_slice(), main_definition.as_slice());
        ("content-main-era", main_definition)
    } else {
        (catalogue.content_revision(), definition)
    };
    let character = fence.character_id.as_bytes().as_slice();
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    let state = sqlx::query(
        "INSERT INTO game_character_quest_states
         (character_id,quest_key,pinned_content_revision,definition_hash,started_character_revision,committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .bind(&callback.quest)
    .bind(revision)
    .bind(definition.as_slice())
    .execute(&mut *tx)
    .await?;
    assert_eq!(state.rows_affected(), 1);
    let seeded = sqlx::query(
        "INSERT INTO game_character_quest_tracks
         (character_id,track_key,quest_key,value,committed_character_revision)
         SELECT character_id,$2,$3,$4,character_revision FROM game_character_roots
         WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character)
    .bind(&track.track)
    .bind(&callback.quest)
    .bind(stage)
    .execute(&mut *tx)
    .await?;
    assert_eq!(seeded.rows_affected(), 1);
    tx.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let quantity = async || -> TestResult<Vec<sqlx::types::Uuid>> {
        Ok(sqlx::query_scalar(
            "SELECT item_instance_id FROM game_item_instances
             WHERE lifecycle=1 AND definition_production_key=$1 ORDER BY item_instance_id",
        )
        .bind(&input.item)
        .fetch_all(&h.pool)
        .await?)
    };
    let offering = Offering {
        position: oteryn_gameplay_quests::quest::world_callbacks::Position {
            x: position.x - 1,
            ..position
        },
        item: input.item.clone(),
        count: input.count,
    };
    input_item(owner, fence, &offering, 580, true).await?;
    let first = quantity().await?;
    assert_eq!(first.len(), 1);
    input_item(owner, fence, &offering, 581, true).await?;
    let before = quantity().await?;
    assert_eq!(before.len(), 2);

    let reference = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", &input.item, "definition-r1"))
        .ok_or("selected note definition")?;
    let map = owner.bundle_map().ok_or("Cathedral map")?;
    assert!(map.facts.movement_items(tile).is_empty());
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(std::num::NonZeroU64::MIN),
        use_with_map_item: Some(MapUseTarget::Object(target)),
        use_with: None,
        use_with_position: None,
    })
    .map_err(debug)?;
    let before_use = owner.owner_now().get();
    // The backpack view lists its newest entry first. Select the second note,
    // not the lowest instance id that an unselected debit would take.
    let (_, result, _) = super::item_craft_fixtures::exchange_selected(
        owner,
        admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        0,
    )
    .await?;
    let value: i64 =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&track.track)
            .fetch_one(&h.pool)
            .await?;
    if stage == track.minimum {
        assert_eq!(result, UseDisposition::Committed);
        assert_eq!(value, track.set);
        assert_eq!(quantity().await?, first);
        let items = map.facts.movement_items(tile);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].facts.appearance_id, effect.appearance);
        assert!(!items[0].facts.pickupable);
        let due = map
            .facts
            .next_movement_decay_time()
            .ok_or("wall note deadline")?;
        let lifetime = u64::from(effect.lifetime_ms) * 1_000;
        assert!((before_use + lifetime..=owner.owner_now().get() + lifetime).contains(&due));
        assert_eq!(map.facts.expire_movement_items(due - 1), 0);
        assert_eq!(map.facts.expire_movement_items(due), 1);
        assert!(map.facts.movement_items(tile).is_empty());
    } else {
        assert_eq!(result, UseDisposition::Rejected);
        assert_eq!(value, stage);
        assert_eq!(quantity().await?, before);
        assert!(map.facts.movement_items(tile).is_empty());
        assert!(map.facts.next_movement_decay_time().is_none());
    }
    eprintln!("POSTGRES_EXECUTED {} at stage {stage}", callback.key);
    Ok(())
}

use super::fixture::id;
use super::quest_world_callbacks_fixtures::{self as callbacks, wire};
use super::questpc8_trader::{prepare_item, say, teleport, trade_intent, visit};

use crate::foundation::{
    MovementFacing, MovementLocalPosition, NpcPlacement, NpcPlacementTable, NpcPlacements,
};

use oteryn_gameplay_quests::quest::world_callbacks::Position;

use oteryn_protocol_oteryn::npc_service::{NpcIntentDisposition, NpcTradeSide};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
    encode_item_use_intent, encode_use_intent,
};

pub(super) const NAME: &str = "authored-thieves-guild";
const QUEST: &str = "oteryn:quest.the_thieves_guild_quest";
const STAGE: &str = "oteryn:quest-progress/quest/u8_2/the_thieves_guild_quest/questline";
const CLAIM: &str = "oteryn:reward-claim.quest.u8_2.the_thieves_guild_quest.reward_end";
const DORIAN: &str = "oteryn:npc.dorian";
const OSWALD: &str = "oteryn:npc.oswald";
const HERBERT: &str = "oteryn:npc.herbert";
const CARINA: &str = "oteryn:npc.carina";
const CHANTALLE: &str = "oteryn:npc.chantalle";
const BERT: &str = "oteryn:npc.black_bert";

const fn at(x: u16, y: u16, floor: i8) -> Position {
    Position { x, y, floor }
}

const AHMET: &str = "oteryn:npc.ahmet";
const NURIK: &str = "oteryn:npc.nurik";
const PERCYBALD: &str = "oteryn:npc.percybald";
const SNAKE_EYE: &str = "oteryn:npc.snake_eye";
const NPCS: [(&str, Position); 10] = [
    (AHMET, at(33126, 32810, -6)),
    (BERT, at(32340, 32206, -6)),
    (CARINA, at(33015, 32048, -6)),
    (CHANTALLE, at(32363, 32792, -7)),
    (DORIAN, at(32318, 32209, -8)),
    (HERBERT, at(32332, 32839, -7)),
    (NURIK, at(32931, 32071, -8)),
    (OSWALD, at(32381, 32220, -7)),
    (PERCYBALD, at(32380, 31786, -7)),
    (SNAKE_EYE, at(32657, 32189, -8)),
];
const TUSK_LOOT: Position = at(32316, 32209, -8);
const VINE: Position = at(32337, 31814, -7);
const VASE: Position = at(32337, 31812, -6);
const GOBLET: Position = at(32551, 32652, -10);
const ROOM: Position = at(32359, 32787, -6);
const VINE_EXIT: Position = at(32337, 31814, -6);
const FISH: Position = at(32359, 32791, -6);
const MESSAGE: Position = at(32598, 32381, -10);
const DAGGER: Position = at(32309, 32211, -8);
const OTHER_REWARDS: [Position; 2] = [at(32309, 32209, -8), at(32309, 32213, -8)];

const OASIS: Position = at(33131, 32661, -7);
const LETTER: Position = at(32902, 32143, -4);

pub(super) fn world(
    native: Option<&crate::content::native_gameplay::NativeGameplayState>,
) -> TestResult<crate::map::boot::BundleWorld> {
    let chests = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .filter(|case| (6271..=6277).contains(&case.unique))
        .collect::<Vec<_>>();
    assert_eq!(chests.len(), 7);
    let mut props = Vec::new();
    let mut cells: Vec<_> = NPCS
        .iter()
        .flat_map(|(_, p)| [*p, at(p.x - 1, p.y, p.floor)])
        .collect();
    for name in [
        "cathedral-note",
        "fish-room-exit",
        "goldfish",
        "sarina-vase",
        "sarina-vine-climb",
        "sarina-vine-descend",
    ] {
        let callback = callbacks::callback(&format!("thieves-guild-{name}"))?;
        let selector = &callback.selector;
        let (position, appearance, ordinal) = if let Some(native) = &selector.native {
            (
                native.position,
                native.appearance,
                u16::from(native.ordinal),
            )
        } else {
            (
                selector.position.ok_or("guild source position")?,
                selector.appearance.ok_or("guild source appearance")?,
                selector.ordinal.ok_or("guild source ordinal")?,
            )
        };
        // Ground occupies slot zero. Keep the captured object at its source top-level ordinal.
        for _ in 1..ordinal {
            props.push((position, 100, Default::default()));
        }
        props.push((
            position,
            appearance,
            oteryn_world_bundle::sector::Attrs {
                unique: selector.unique,
                ..Default::default()
            },
        ));
        cells.push(at(position.x - 1, position.y, position.floor));
        cells.extend(callback.teleport);
    }
    cells.push(TUSK_LOOT);
    // The key shares the exit's door but lands on its own tile inside the room.
    cells.extend(callbacks::callback("thieves-guild-fish-room-key")?.teleport);
    super::quest_catalogue_chests_fixtures::catalogue_source_worlds_with_items(
        &chests, &props, &cells, false, native,
    )
}

async fn install(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    let model = crate::content::NpcDataCatalogue::load(
        std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../../content")),
        std::ffi::OsStr::new("world"),
        crate::content::npc_catalogue_preproduction_limits(),
    )
    .map_err(debug)?
    .service_model_for_project()
    .map_err(debug)?;
    // The boot admits every NPC with a quest exchange (bundle_npcs.rs). Without that
    // list Nurik has no talk entry: his only dialogue is the greeting of this quest.
    let rewards = oteryn_gameplay_quests::quest::reward_callbacks::load().map_err(debug)?;
    let native_npcs = rewards
        .iter()
        .filter(|reward| reward.carried_item.is_none())
        .map(|reward| reward.npc.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    owner.states.chat.install_npc_talk(std::sync::Arc::new(
        crate::gameplay_transport::npc_talk::NpcTalkBook::from_model_with_native_quests(
            &model,
            &native_npcs,
        ),
    ));
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Thieves Guild", owner.owner_now());
    owner.states.chat.set_npc_service(admitted.game_session_id);
    let npcs = NPCS
        .into_iter()
        .map(|(key, position)| NpcPlacements {
            key: key.into(),
            placements: vec![NpcPlacement {
                x: position.x,
                y: position.y,
                floor: position.floor,
                direction: MovementFacing::North,
            }],
        })
        .collect();
    owner
        .runtime
        .lock()
        .await
        .place_npcs(&NpcPlacementTable { npcs }, |_| true, true)
        .map_err(debug)?;
    Ok(())
}

async fn expect(h: &Harness, expected_stage: i64, items: &[(u32, i64)]) -> TestResult {
    let stage: i64 = sqlx::query_scalar(
        "SELECT COALESCE((SELECT value FROM game_character_quest_tracks
          WHERE character_id=encode($1,'hex')::uuid AND quest_key=$2 AND track_key=$3),0)",
    )
    .bind(id(41).as_slice())
    .bind(QUEST)
    .bind(STAGE)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(stage, expected_stage);
    for &(item, count) in items {
        assert_eq!(
            quantity(h, item).await?,
            count,
            "stage {stage}, item {item}"
        );
    }
    Ok(())
}

async fn quantity(h: &Harness, item: u32) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT COALESCE(sum(i.quantity),0)::bigint
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item
         WHERE i.definition_production_key=$3 AND i.lifecycle=1",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .bind(format!("oteryn:item.tibia.i{item}"))
    .fetch_one(&h.pool)
    .await?)
}

async fn buy(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    npc: &str,
    item: u32,
    expected: NpcIntentDisposition,
) -> TestResult {
    let entity = visit(owner, admitted, npc).await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;
    let intent = trade_intent(
        owner,
        entity,
        npc,
        &format!("oteryn:item.tibia.i{item}"),
        NpcTradeSide::Buy,
    )
    .await?;
    let first_id = admitted.continuity.next_command_id;
    let outcome = super::grizzly_npc_fixtures::wire::trade(
        owner, admitted, h, first_id, &intent, None, false,
    )
    .await?;
    assert_eq!(outcome, [expected], "{npc}, item {item}");
    Ok(())
}

async fn talk(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: &str,
    texts: &[&str],
) -> TestResult {
    let entity = visit(owner, admitted, npc).await?;
    let mut next = admitted.continuity.next_command_id;
    say(owner, admitted, entity, &mut next, texts).await
}

async fn target_at(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    at: Position,
    ordinal: u8,
) -> TestResult<WorldObjectTarget> {
    teleport(
        owner,
        admitted,
        MovementLocalPosition {
            x: i32::from(at.x - 1),
            y: i32::from(at.y),
            floor: -i16::from(at.floor),
        },
    )
    .await?;
    let map = owner.bundle_map().ok_or("map")?;
    let key = oteryn_world_bundle::bundle::placement_key(at.floor, at.x, at.y, ordinal)
        .ok_or("source placement")?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    Ok(WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    })
}

async fn use_at(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    at: Position,
    ordinal: u8,
    tool: Option<u32>,
) -> TestResult<()> {
    let target = target_at(owner, admitted, at, ordinal).await?;
    owner.clock_origin -= std::time::Duration::from_secs(1);
    let command = admitted.continuity.next_command_id;
    let disposition = if let Some(item) = tool {
        let reference = owner
            .active_generation
            .and_then(|generation| generation.native_gameplay())
            .and_then(|native| native.item_index())
            .and_then(|index| {
                index.definition_ref(
                    "Item",
                    &format!("oteryn:item.tibia.i{item}"),
                    "definition-r1",
                )
            })
            .ok_or("carried tool definition")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: Some(MapUseTarget::Object(target)),
            use_with_position: None,
        })
        .map_err(debug)?;
        let (next, outcome, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            command,
            &payload,
            Some(reference),
        )
        .await?;
        *admitted = next;
        outcome
    } else {
        let result = wire(
            owner,
            admitted,
            command,
            2,
            encode_use_intent(&target).map_err(debug)?,
        )
        .await?;
        decode_use_result(&result).map_err(debug)?
    };
    assert_eq!(disposition, UseDisposition::Committed, "{at:?}");
    Ok(())
}

async fn journal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    quest_index: u32,
    completed: bool,
) -> TestResult {
    use oteryn_protocol_oteryn::quest_log::{
        QuestLogQuery, QuestLogView, decode_quest_log, encode_quest_log_query,
    };
    let payload = encode_quest_log_query(&QuestLogQuery::ListOnly).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let response = wire(owner, admitted, command, 22, payload).await?;
    let Some(QuestLogView::List(quests)) = decode_quest_log(&response).map_err(debug)?.view else {
        return Err("quest journal list".into());
    };
    let quest = quests
        .iter()
        .find(|q| q.quest_index == quest_index)
        .ok_or("Thieves Guild journal entry")?;
    assert_eq!(quest.completed, completed);
    Ok(())
}

pub(super) async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[3, 4, 6, 11, 13, 15, 16, 18],
        )
        .ok_or("journey capabilities")?;
    install(owner, admitted).await?;
    assert!(owner.premium_gate(id(40)).await.premium_current());
    expect(h, 0, &[(3044, 0), (7404, 0)]).await?;
    talk(owner, admitted, DORIAN, &["join", "yes"]).await?;
    expect(h, 1, &[(3044, 0)]).await?;

    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    let log =
        oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?.content;
    let quest_index = u32::try_from(
        log.active()
            .quests()
            .iter()
            .position(|q| q.key == QUEST)
            .ok_or("native Thieves Guild journal")?,
    )?;
    owner.quest_log_content = Some(
        crate::gameplay_transport::quest_log::QuestLogLines::new(log)
            .ok_or("quest journal bounds")?,
    );
    journal(owner, admitted, quest_index, false).await?;
    talk(owner, admitted, DORIAN, &["mission"]).await?;
    expect(h, 1, &[(3044, 0)]).await?;

    // Model outside-world loot as a physical drop, then collect its advertised handle.
    super::questpc8_magic_sword_fixtures::raise_level(owner, admitted, 50, 200).await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "loot fence")?
        .ok_or("loot fence")?;
    callbacks::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: TUSK_LOOT,
            item: "oteryn:item.tibia.i3044".into(),
            count: 10,
        },
        401,
        false,
    )
    .await?;
    // The fixture drop bypasses the normal movement dispatcher.
    owner.states.loop_ground.invalidate();
    expect(h, 1, &[(3044, 0)]).await?;
    super::annihilator_route_fixtures::step(
        owner,
        admitted,
        oteryn_protocol_oteryn::world_spatial::StepDirection::West,
    )
    .await?;
    expect(h, 1, &[(3044, 0)]).await?;
    super::l6_world_pickups_fixtures::pickup_at(
        owner,
        admitted,
        TUSK_LOOT,
        "oteryn:item.tibia.i3044",
        10,
        false,
    )
    .await?;
    prepare_item(owner, admitted, 3035, 84, 402).await?;
    expect(h, 1, &[(3044, 10), (3035, 84)]).await?;
    buy(
        owner,
        admitted,
        h,
        BERT,
        130,
        NpcIntentDisposition::Rejected,
    )
    .await?;
    expect(h, 1, &[(130, 0), (3035, 84)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 2, &[(3044, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    buy(owner, admitted, h, DORIAN, 7889, NpcIntentDisposition::Ok).await?;
    expect(h, 2, &[(7889, 1), (227, 0)]).await?;
    use_at(owner, admitted, VINE, 3, None).await?;
    owner
        .states
        .quest_callbacks
        .fixture_outcome_roll
        .store(70, std::sync::atomic::Ordering::Relaxed);
    use_at(owner, admitted, VASE, 1, Some(7889)).await?;
    expect(h, 2, &[(7889, 0), (227, 0)]).await?;
    buy(owner, admitted, h, DORIAN, 7889, NpcIntentDisposition::Ok).await?;
    owner
        .states
        .quest_callbacks
        .fixture_outcome_roll
        .store(71, std::sync::atomic::Ordering::Relaxed);
    use_at(owner, admitted, VASE, 1, Some(7889)).await?;
    expect(h, 2, &[(7889, 1), (227, 1)]).await?;
    use_at(owner, admitted, VINE_EXIT, 1, None).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 3, &[(227, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    talk(owner, admitted, OSWALD, &["invitation", "yes", "yes"]).await?;
    expect(h, 3, &[(7933, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 4, &[(7933, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    talk(owner, admitted, SNAKE_EYE, &["documents"]).await?;
    talk(owner, admitted, AHMET, &["documents"]).await?;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(owner, admitted).await?;
    super::qengine_kill_stories_fixtures::death(owner, admitted, "oteryn:creature.nomad", 4010)
        .await?;
    assert_eq!(
        super::questpc7_ferumbras_fixtures::value(
            owner,
            admitted,
            "oteryn:quest-progress/quest/u8_2/the_thieves_guild_quest/mission04",
        )
        .await?,
        4
    );
    use_at(owner, admitted, OASIS, 1, None).await?;
    talk(owner, admitted, AHMET, &["documents", "yes"]).await?;
    expect(h, 4, &[(7866, 1)]).await?;
    talk(
        owner,
        admitted,
        PERCYBALD,
        &["disguise", "yes", "backstage"],
    )
    .await?;
    expect(h, 4, &[(7865, 0), (7866, 1)]).await?;
    let (x, y, floor) = super::quest_catalogue_chests_fixtures::cases()?
        .into_iter()
        .find(|case| case.root == "oteryn:item.tibia.i8117")
        .ok_or("theatre script")?
        .position;
    use_at(owner, admitted, Position { x, y, floor }, 1, None).await?;
    expect(h, 4, &[(8117, 1), (7865, 0)]).await?;
    talk(
        owner,
        admitted,
        PERCYBALD,
        &[
            "test",
            "yes",
            "I don't think so, dear doctor!",
            "yes",
            "Watch out! It's a trap!",
            "yes",
            "Look! It's Lucky, the wonder dog!",
            "yes",
            "Ahhhhhh!",
            "yes",
            "Hahaha! Now drop your weapons or else...",
            "yes",
        ],
    )
    .await?;
    expect(h, 4, &[(7865, 1), (7866, 1)]).await?;
    super::bridge_disguise::activate(owner, admitted).await?;
    expect(h, 4, &[(7865, 0), (7866, 1)]).await?;
    talk(
        owner,
        admitted,
        NURIK,
        &["dwarven bridge", "yes", "yes", "yes", "yes"],
    )
    .await?;
    expect(h, 4, &[(7866, 0), (7871, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 5, &[(7871, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    use_at(owner, admitted, GOBLET, 1, None).await?;
    expect(h, 5, &[(7870, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 6, &[(7870, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    talk(owner, admitted, HERBERT, &["letter", "gold", "yes"]).await?;
    expect(h, 6, &[(7940, 1)]).await?;
    talk(owner, admitted, CARINA, &["precious necklace", "yes"]).await?;
    expect(h, 6, &[(7940, 0), (7939, 1)]).await?;
    talk(owner, admitted, CHANTALLE, &["key"]).await?;
    expect(h, 6, &[(7939, 0), (7934, 1)]).await?;
    use_at(owner, admitted, ROOM, 1, Some(7934)).await?;
    expect(h, 6, &[(7934, 0), (7936, 0)]).await?;
    use_at(owner, admitted, FISH, 3, None).await?;
    expect(h, 6, &[(7936, 1)]).await?;
    use_at(owner, admitted, ROOM, 1, None).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 7, &[(7936, 0)]).await?;

    talk(owner, admitted, DORIAN, &["mission"]).await?;
    use_at(owner, admitted, LETTER, 1, None).await?;
    expect(h, 7, &[(7935, 1)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 8, &[(7935, 0)]).await?;
    talk(owner, admitted, DORIAN, &["mission"]).await?;
    expect(h, 8, &[(7873, 1)]).await?;
    use_at(owner, admitted, MESSAGE, 1, Some(7873)).await?;
    expect(h, 8, &[(7873, 0), (7404, 0)]).await?;
    talk(owner, admitted, DORIAN, &["mission", "yes"]).await?;
    expect(h, 9, &[(7404, 0)]).await?;
    journal(owner, admitted, quest_index, true).await?;
    buy(owner, admitted, h, BERT, 130, NpcIntentDisposition::Ok).await?;
    expect(h, 9, &[(7404, 0), (130, 1)]).await?;

    let target = target_at(owner, admitted, DAGGER, 1).await?;
    let payload = encode_use_intent(&target).map_err(debug)?;
    let command = admitted.continuity.next_command_id;
    let result = wire(owner, admitted, command, 2, payload.clone()).await?;
    assert_eq!(
        decode_use_result(&result).map_err(debug)?,
        UseDisposition::Committed
    );
    expect(h, 9, &[(7404, 1), (8021, 0), (8073, 0)]).await?;
    owner
        .states
        .quest_sessions
        .lock()
        .map_err(debug)?
        .remove(&admitted.game_session_id);
    owner.admit_quest_session(admitted).await;
    assert_eq!(wire(owner, admitted, command, 2, payload).await?, result);
    for at in [DAGGER, OTHER_REWARDS[0], OTHER_REWARDS[1]] {
        let target = target_at(owner, admitted, at, 1).await?;
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let refused = wire(
            owner,
            admitted,
            admitted.continuity.next_command_id,
            2,
            encode_use_intent(&target).map_err(debug)?,
        )
        .await?;
        assert_eq!(
            decode_use_result(&refused).map_err(debug)?,
            UseDisposition::NothingToUse
        );
        expect(h, 9, &[(7404, 1), (8021, 0), (8073, 0)]).await?;
    }
    let fees: Vec<i64> = sqlx::query_scalar(
        "SELECT fee_gold_units FROM game_quest_reward_fees ORDER BY fee_gold_units",
    )
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(fees, [1000, 1000, 1000, 5000]);
    let completions: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_receipts WHERE quest_key=$1 AND completes",
    )
    .bind(QUEST)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(completions, 1);
    let claims: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_reward_claim_mint_receipts WHERE claim_production_key=$1",
    )
    .bind(CLAIM)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(claims, 1);
    eprintln!("POSTGRES_EXECUTED {NAME}");
    Ok(())
}
