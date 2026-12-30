use super::fixture::{Harness, debug};
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::map_door::WORLD_USE_WITH_COOLDOWN;
use oteryn_gameplay_world::map::view::MapFacts;

use super::{AdmittedSession, ComposedFreshAdmission, TestResult};

use oteryn_gameplay_quests::quest::{barbarian_mead, world_callbacks::Position};

use oteryn_protocol_oteryn::world_object::{UseDisposition, WorldObjectTarget};

pub(super) const AT: Position = Position {
    x: 32154,
    y: 31028,
    floor: -5,
};

const MISSION: &str = "oteryn:quest-progress/quest/u8_0/barbarian_test/mission03";

const KEY: &str = "oteryn:quest-callback/qm48/mammoth";

pub(super) const BARREL: Position = Position {
    x: 32201,
    y: 31154,
    floor: -7,
};
pub(super) const BEAR: Position = Position {
    x: 32253,
    y: 31049,
    floor: -5,
};
const EMPTY_HORN: &str = "oteryn:item.tibia.i7140";
const FULL_HORN: &str = "oteryn:item.tibia.i7141";
const HUG: &str = "oteryn:quest-callback/barbarian-test/hug-bear";

pub(super) const DANKWART: &str = "oteryn:npc.dankwart";
pub(super) const TAVERN: Position = Position {
    x: 32202,
    y: 31160,
    floor: -7,
};
const MAMMOTH_APPROACH: Position = Position { y: AT.y - 1, ..AT };
const MUG: &str = "oteryn:item.tibia.i2880";
const ICE_ISLANDS_BEFORE_SVEN_ROUND_FIX: &str =
    "8795c038873f036667b9c75335f73a80544b12e25fb72e7da15f90531c4e388d";

pub(super) fn journey_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    start: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    super::qc_pinned_world::crop(native, start, &[BARREL, TAVERN, BEAR, AT])
}

pub(super) async fn journey(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
) -> TestResult {
    use super::classic_quests_fixtures::install_published;
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let [sven, dankwart] =
        install_published(owner, admitted, ["oteryn:npc.sven", DANKWART], &npcs).await?;
    journey_with_npcs(owner, admitted, h, sven, dankwart).await
}

pub(super) async fn journey_with_npcs(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    sven: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
    dankwart: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    let (bytes, _) = super::qc_pinned_world::artifact()?;
    let npcs = oteryn_world_bundle::bundle::visit(&bytes, |_, _| Ok(()))?.npcs;
    drop(bytes);
    let hosts = super::classic_quests_fixtures::install_published(
        owner,
        admitted,
        ["oteryn:npc.sven", DANKWART],
        &npcs,
    )
    .await?;
    journey_with(owner, admitted, h, hosts).await
}

/// [`journey`] in a World that already placed Sven and Dankwart.
pub(super) async fn journey_with(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    [sven, dankwart]: [oteryn_protocol_oteryn::world_spatial_entities::EntityRef; 2],
) -> TestResult {
    use super::classic_quest_native_fixtures::{use_object, use_tool};
    use super::classic_quests_fixtures::{progress, travel};
    use super::qengine_rewards_fixtures::wire_conversation;
    use super::quest_world_callbacks_fixtures::{
        input_item, native_journal_description_and_resume,
    };
    use super::shards_research_fixtures::speak_quest_wire as speak;
    use oteryn_gameplay_quests::quest::reward_callbacks;
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::npc_service::{CAPABILITY_NPC_SERVICE_V1, NpcIntentDisposition};

    super::qd_world_fixtures::select_talk_capabilities(
        owner,
        admitted,
        &[
            CAPABILITY_NPC_SERVICE_V1,
            oteryn_protocol_oteryn::quest_log::CAPABILITY_QUEST_LOG_V1,
        ],
    )?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "Sven item fence lookup")?
        .ok_or("Sven item fence")?;
    let story = barbarian_mead::TRACKS[0];
    let start = horn_start(BARREL);
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 0);
    for (source, item, count) in [
        (951, "oteryn:item.tibia.i5902", 64),
        (952, "oteryn:item.tibia.i3031", 15),
    ] {
        input_item(
            owner,
            fence.item_fence(),
            &Offering {
                position: start,
                item: item.into(),
                count,
            },
            source,
            true,
        )
        .await?;
    }

    let rewards = reward_callbacks::offered_for(
        owner
            .quest_catalogue
            .as_ref()
            .ok_or("Sven quest catalogue")?,
    )?;
    let briefing = rewards
        .iter()
        .find(|callback| callback.key == "oteryn:quest-reward/sven-start")
        .ok_or("Sven's native briefing")?;
    assert_eq!(
        wire_conversation(
            owner,
            admitted,
            sven,
            briefing,
            false,
            vec!["hi", "barbarian", "test", "yes", "yes"],
        )
        .await?
        .0,
        NpcIntentDisposition::Ok
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 1);
    assert_eq!(mead_streak(h).await?, -1);
    // Resume the actual briefing receipt under the definition saved before the fix.
    let mut save = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *save)
        .await?;
    for statement in [
        "UPDATE game_character_quest_states SET definition_hash = decode($1, 'hex') WHERE quest_key = $2 AND character_id = encode($3, 'hex')::uuid",
        "UPDATE game_character_quest_receipts SET definition_hash = decode($1, 'hex') WHERE quest_key = $2 AND character_id = encode($3, 'hex')::uuid",
    ] {
        let updated = sqlx::query(statement)
            .bind(ICE_ISLANDS_BEFORE_SVEN_ROUND_FIX)
            .bind(barbarian_mead::QUEST)
            .bind(fence.character_id.as_bytes().as_slice())
            .execute(&mut *save)
            .await?;
        assert_eq!(updated.rows_affected(), 1);
    }
    save.commit().await?;
    owner
        .refresh_quest_session(admitted.game_session_id, false)
        .await;

    // Spend another honeycomb only when native barrel use has exhausted the round.
    for _ in 0..64 {
        let streak = mead_streak(h).await?;
        speak(owner, admitted, sven, &["hi", "mead", "yes"]).await?;
        assert_eq!(progress(owner, admitted, owner.character, story).await?, 2);
        assert_eq!(
            mead_streak(h).await?,
            streak,
            "Sven refills the round without resetting the saved streak"
        );
        assert_eq!(
            progress(owner, admitted, owner.character, barbarian_mead::TRACKS[3]).await?,
            0
        );
        for _ in 0..22 {
            assert_eq!(
                use_object(owner, admitted, BARREL, 2).await?,
                UseDisposition::Committed
            );
            if progress(owner, admitted, owner.character, story).await? != 2 {
                break;
            }
        }
        if progress(owner, admitted, owner.character, story).await? == 3 {
            break;
        }
        assert_eq!(progress(owner, admitted, owner.character, story).await?, 1);
    }
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 3);
    assert_eq!(
        progress(owner, admitted, owner.character, barbarian_mead::TRACKS[2]).await?,
        9
    );
    speak(owner, admitted, sven, &["hi", "barbarian mead"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 4);
    let map = owner.bundle_map().ok_or("Sven's native barrel map")?;
    let barrel = oteryn_world_bundle::bundle::placement_key(BARREL.floor, BARREL.x, BARREL.y, 2)
        .ok_or("Sven's native barrel placement")?;
    assert!(
        map.facts
            .quest_callback_capacity(barrel, map.facts.object_revision(barrel), 0),
        "the mead trial leaves its barrel available for the earned horn"
    );
    tokio::time::sleep(WORLD_USE_WITH_COOLDOWN).await;
    assert_eq!(
        use_tool(owner, admitted, 7140, BARREL, 2, 0).await?,
        UseDisposition::Committed
    );

    travel(owner, admitted, horn_start(BEAR)).await?;
    owner.clock_origin -= WORLD_USE_WITH_COOLDOWN;
    assert_eq!(
        use_tool(owner, admitted, 7141, BEAR, 2, 0).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        use_object(owner, admitted, BEAR, 2).await?,
        UseDisposition::Committed
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 5);
    travel(owner, admitted, start).await?;
    speak(owner, admitted, sven, &["hi", "bear hugging"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 6);

    travel(owner, admitted, TAVERN).await?;
    buy_mead(owner, admitted, dankwart).await?;
    assert_eq!(filled_mead_mugs(h).await?, 3);
    let purchases: (i64, i64) = sqlx::query_as(
        "SELECT count(*), coalesce(sum(total_gold_units), 0)::bigint FROM game_npc_trades
         WHERE npc_key = $1 AND item_definition_production_key = $2 AND fluid_subtype = 16",
    )
    .bind(DANKWART)
    .bind(MUG)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(purchases, (3, 15));
    let mug = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|items| items.definition_ref("Item", MUG, "definition-r1"))
        .ok_or("native mug definition")?;
    travel(owner, admitted, MAMMOTH_APPROACH).await?;
    assert_eq!(
        use_object(owner, admitted, AT, 1).await?,
        UseDisposition::Rejected
    );
    let drink = oteryn_protocol_oteryn::world_object::encode_item_use_intent(
        &oteryn_protocol_oteryn::world_object::UseIntent {
            target: oteryn_protocol_oteryn::world_object::UseTarget::Item(
                std::num::NonZeroU64::MIN,
            ),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        },
    )
    .map_err(debug)?;
    for offset in 0..3 {
        owner.clock_origin -= std::time::Duration::from_secs(1);
        let (next, result, _) = super::item_craft_fixtures::exchange_selected(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &drink,
            Some(mug),
            offset,
        )
        .await?;
        *admitted = next;
        assert_eq!(
            result,
            UseDisposition::Committed,
            "drink Dankwart's mug {}",
            offset + 1
        );
    }
    assert_eq!(filled_mead_mugs(h).await?, 0);
    assert_eq!(
        use_object(owner, admitted, AT, 1).await?,
        UseDisposition::Committed
    );
    assert_eq!(
        progress(owner, admitted, owner.character, MISSION).await?,
        2
    );
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 7);
    travel(owner, admitted, start).await?;
    speak(owner, admitted, sven, &["hi", "mammoth"]).await?;
    assert_eq!(progress(owner, admitted, owner.character, story).await?, 8);

    let awards: (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key = 'oteryn:quest-reward/sven-mammoth-report' AND completes),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/honorary_barbarian'),
                (SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/bearhugger')",
    ).fetch_one(&h.pool).await?;
    assert_eq!(awards, (1, 1, 1));
    let saved_definition: String = sqlx::query_scalar(
        "SELECT encode(definition_hash, 'hex') FROM game_character_quest_states WHERE quest_key = $1 AND character_id = encode($2, 'hex')::uuid",
    )
    .bind(barbarian_mead::QUEST)
    .bind(fence.character_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(saved_definition, ICE_ISLANDS_BEFORE_SVEN_ROUND_FIX);
    let journal = native_journal_description_and_resume(
        owner,
        admitted,
        "The Ice Islands Quest",
        "The Honorary Barbarian",
        true,
    )
    .await?;
    assert!(
        journal.to_lowercase().contains("honorary barbarian"),
        "{journal}"
    );
    Ok(())
}

async fn mead_streak(h: &Harness) -> TestResult<i64> {
    Ok(
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key = $1")
            .bind(barbarian_mead::TRACKS[2])
            .fetch_optional(&h.pool)
            .await?
            .unwrap_or(-1),
    )
}

async fn filled_mead_mugs(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_item_fluid_states f JOIN game_item_instances i USING (item_instance_id)
         WHERE i.lifecycle = 1 AND i.definition_production_key = $1 AND f.fluid_subtype = 16",
    )
    .bind(MUG)
    .fetch_one(&h.pool)
    .await?)
}

async fn buy_mead(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    npc: oteryn_protocol_oteryn::world_spatial_entities::EntityRef,
) -> TestResult {
    use oteryn_protocol_oteryn::npc_service::{self as wire, NpcIntentDisposition, NpcTradeSide};
    let book = owner
        .states
        .chat
        .npc_talk()
        .ok_or("Sven journey NPC book")?;
    let entry = book.get(DANKWART).ok_or("Dankwart's authored shop")?;
    let runtime = owner.runtime.lock().await;
    let items = crate::gameplay_transport::item_ref_admission::pinned_index(
        &runtime,
        owner.active_generation,
    )
    .ok_or("Dankwart item index")?;
    let (index, (offer, _)) = oteryn_gameplay_npc::npc_command::projected(entry.offers(), items)
        .enumerate()
        .find(|(_, (offer, source))| {
            offer.side == NpcTradeSide::Buy && source.item.key == MUG && source.sub_type == Some(16)
        })
        .ok_or("Dankwart must sell a mug of mead")?;
    drop(runtime);
    assert_eq!(offer.unit_price, 5);
    let command = admitted.continuity.next_command_id;
    let talk = |text: &str| {
        wire::encode_npc_talk_intent(&wire::NpcTalkIntent {
            npc_actor: npc,
            text: text.into(),
        })
        .map_err(debug)
    };
    let purchase = wire::encode_npc_trade_intent(&wire::NpcTradeIntent {
        npc_actor: npc,
        catalogue_revision: book.catalogue_revision(),
        offer_index: u32::try_from(index)?,
        side: NpcTradeSide::Buy,
        quantity: 1,
        expected_unit_price: offer.unit_price,
    })
    .map_err(debug)?;
    owner.clock_origin -= std::time::Duration::from_secs(2);
    // The native fluid receipt owns one vessel. Buy each of the three distinct mugs.
    let requests = ["hi", "trade", "buy mug 1", "buy mug 2", "buy mug 3"];
    let mut commands = vec![
        (command, wire::COMMAND_TYPE_NPC_TALK_INTENT, talk("hi")?),
        (
            command + 1,
            wire::COMMAND_TYPE_NPC_TALK_INTENT,
            talk("trade")?,
        ),
    ];
    commands.extend(
        (command + 2..command + 5)
            .map(|id| (id, wire::COMMAND_TYPE_NPC_TRADE_INTENT, purchase.clone())),
    );
    let replies =
        super::quest_world_callbacks_fixtures::wire_commands(owner, admitted, commands).await?;
    for (response, request) in replies.iter().zip(requests) {
        assert_eq!(
            wire::decode_npc_intent_result(response).map_err(debug)?,
            NpcIntentDisposition::Ok,
            "Dankwart: {request}"
        );
    }
    Ok(())
}

pub(super) fn horn_start(position: Position) -> Position {
    if position == BARREL {
        Position {
            x: position.x + 1,
            ..position
        }
    } else {
        Position {
            y: position.y + 1,
            ..position
        }
    }
}

pub(super) fn horn_world(
    native: &crate::content::native_gameplay::NativeGameplayState,
    position: Position,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{
        ExpectedTile, NativeCrop, native_scene_with_appearances,
    };
    let (bytes, floor, ids): (&[u8], _, _) = if position == BARREL {
        (
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x125-y121.b3"
            )),
            7,
            vec![408, 2321, 7142],
        )
    } else {
        (
            include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z05-x125-y121.b3"
            )),
            5,
            vec![4559, 4728, 7174],
        )
    };
    let Position { x, y, .. } = position;
    let start = horn_start(position);
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes,
            region: (floor, 125, 121),
            bounds: (x - 1, y - 1, x + 2, y + 2),
            start: (start.x, start.y),
            expected: vec![ExpectedTile {
                position: (x, y),
                ids,
                counted_entry: None,
            }],
        }],
        &[],
        &[7175],
    )
}

pub(super) fn horn_catalogue(
    original: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
) -> TestResult<oteryn_gameplay_quests::quest::QuestStateCatalogue> {
    use oteryn_gameplay_quests::quest::QuestStateCatalogue;
    let mut tracks = Vec::new();
    for (key, initial) in [
        (barbarian_mead::TRACKS[0], 4),
        (
            "oteryn:quest-progress/quest/u8_0/barbarian_test/mission02",
            1,
        ),
    ] {
        let mut track = original.track(key).ok_or("Barbarian Test track")?.clone();
        track.initial = initial;
        tracks.push(track);
    }
    let keys = [callback.key.as_str(), HUG];
    let transitions = keys
        .into_iter()
        .map(|key| {
            original
                .transition(key)
                .cloned()
                .ok_or("Barbarian Test transition")
        })
        .collect::<Result<_, _>>()?;
    QuestStateCatalogue::new(original.content_revision(), tracks, transitions).map_err(debug)
}

pub(super) async fn exercise_horn(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    position: Position,
) -> TestResult {
    use oteryn_gameplay_quests::quest::world_callbacks::Offering;
    use oteryn_protocol_oteryn::world_object::{
        MapUseTarget, UseIntent, UseTarget, encode_item_use_intent, encode_use_intent,
    };
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("quest fence")?;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("capabilities")?;
    let item = if position == BARREL {
        EMPTY_HORN
    } else {
        FULL_HORN
    };
    super::quest_world_callbacks_fixtures::input_item(
        owner,
        fence.item_fence(),
        &Offering {
            position: horn_start(position),
            item: item.into(),
            count: 1,
        },
        951,
        true,
    )
    .await?;
    let source = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", item, "definition-r1"))
        .ok_or("horn reference")?;
    let map = owner.bundle_map().ok_or("horn source map")?;
    let key = oteryn_world_bundle::bundle::placement_key(position.floor, position.x, position.y, 2)
        .ok_or("horn placement")?;
    let target = || {
        let mut placement = map.overlay.base().digest().to_vec();
        placement.extend_from_slice(&key.to_be_bytes());
        WorldObjectTarget {
            placement,
            expected_revision: map.facts.object_revision(key),
        }
    };
    let use_interval = std::time::Duration::from_millis(250);
    let tile = |point: Position| crate::map::overlay::TilePos {
        x: point.x,
        y: point.y,
        floor: point.floor,
    };
    let cue_cursor = || {
        map.facts
            .movement_effects_since(0)
            .last()
            .map_or(0, |entry| entry.0)
    };
    let assert_cue = |cursor, point, effect| {
        let cues = map.facts.movement_effects_since(cursor);
        assert_eq!(cues.len(), 1, "one cue from the successful horn action");
        assert_eq!((cues[0].1, cues[0].2), (tile(point), effect));
    };
    if position == BEAR {
        let cursor = cue_cursor();
        let before = bear_health(owner, admitted).await?;
        let payload = encode_use_intent(&target()).map_err(debug)?;
        let (next, result, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            None,
        )
        .await?;
        *admitted = next;
        assert_eq!(
            result,
            UseDisposition::Committed,
            "bare USE on the awake bear resolves a hit"
        );
        assert!((10..=30).contains(&(before - bear_health(owner, admitted).await?)));
        assert_cue(cursor, horn_start(position), 3);
        tokio::time::sleep(use_interval).await;
    }
    let horn_use = |targeted: bool| {
        encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(std::num::NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: targeted.then(|| MapUseTarget::Object(target())),
            use_with_position: None,
        })
        .map_err(debug)
    };
    let payload = horn_use(true)?;
    let before_stun = owner.owner_now().get();
    let cursor = cue_cursor();
    let (next, result, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(source),
    )
    .await?;
    *admitted = next;
    assert_eq!(
        result,
        UseDisposition::Committed,
        "selected horn at its donor selector"
    );
    assert_cue(cursor, position, if position == BARREL { 13 } else { 32 });
    let appearance = || {
        let placement = map
            .overlay
            .base()
            .tile(position.x, position.y, position.floor)
            .ok_or("bear tile")?;
        let (pos, ordinal) = crate::map::view::placement_of(key).ok_or("bear position")?;
        map.facts
            .base_entry(pos, ordinal, placement.ids()[2])
            .map(|item| item.appearance_id)
            .ok_or("bear appearance")
    };
    if position == BEAR {
        assert_eq!(appearance()?, 7175);
        let due = map.facts.next_movement_decay_time().ok_or("bear decay")?;
        assert!((before_stun + 5_000_000..=owner.owner_now().get() + 5_000_000).contains(&due));
        assert_eq!(map.facts.expire_movement_items(due - 1), 0);
        assert_eq!(appearance()?, 7175);
        assert_eq!(map.facts.expire_movement_items(due), 1);
        assert_eq!(appearance()?, 7174);
        tokio::time::sleep(use_interval).await;
        let (next, result, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &horn_use(false)?,
            Some(source),
        )
        .await?;
        *admitted = next;
        assert_eq!(result, UseDisposition::Committed);
        let due = map
            .facts
            .next_movement_decay_time()
            .ok_or("second bear decay")?;
        tokio::time::sleep(use_interval).await;
        let cursor = cue_cursor();
        let payload = encode_use_intent(&target()).map_err(debug)?;
        let (next, result, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            None,
        )
        .await?;
        *admitted = next;
        assert_eq!(
            result,
            UseDisposition::Committed,
            "bare USE hugs the stunned bear"
        );
        assert_cue(cursor, position, 33);
        assert_eq!(appearance()?, 7174);
        assert_eq!(
            map.facts.expire_movement_items(due),
            0,
            "hug invalidates the stun timer"
        );
        let snapshot = owner
            .root
            .read_character_quest_state(owner.character, fence.character_id)
            .await
            .map_err(debug)?;
        assert_eq!(snapshot.tracks().get(barbarian_mead::TRACKS[0]), Some(&5));
        let achievements: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements WHERE achievement_key = 'oteryn:achievement/bearhugger'",
        ).fetch_one(&h.pool).await?;
        assert_eq!(achievements, 1);
        tokio::time::sleep(use_interval).await;
        let before = bear_health(owner, admitted).await?;
        let payload = encode_use_intent(&target()).map_err(debug)?;
        let (next, result, _) = super::item_craft_fixtures::exchange(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            None,
        )
        .await?;
        *admitted = next;
        assert_eq!(result, UseDisposition::Committed);
        assert!((10..=30).contains(&(before - bear_health(owner, admitted).await?)));
    }
    assert_eq!(
        super::qengine_outfit_stories_fixtures::quantity(h, EMPTY_HORN).await?,
        0
    );
    assert_eq!(
        super::qengine_outfit_stories_fixtures::quantity(h, FULL_HORN).await?,
        1
    );
    Ok(())
}

async fn bear_health(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult<u32> {
    let runtime = owner.runtime.lock().await;
    let states = owner.states.spell_states.lock().await;
    Ok(crate::gameplay_transport::actor_spell::observe_vitals(
        &runtime,
        &states,
        admitted.runtime_actor.ok_or("bear trial actor")?,
        admitted.game_session_id,
    )
    .ok_or("bear trial vitals")?
    .1
    .health)
}

pub(super) fn world(
    native: &crate::content::native_gameplay::NativeGameplayState,
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{
        ExpectedTile, NativeCrop, native_scene_with_appearances,
    };
    native_scene_with_appearances(
        native,
        vec![NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z05-x125-y121.b3"
            )),
            region: (5, 125, 121),
            bounds: (32152, 31026, 32156, 31030),
            start: (32154, 31027),
            expected: vec![ExpectedTile {
                position: (32154, 31028),
                ids: vec![6592, 7176],
                counted_entry: None,
            }],
        }],
        &[],
        &[7177],
    )
}

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    lose_ack: bool,
) -> TestResult {
    use oteryn_gameplay_domain::domain::condition::{ConditionType, ConditionValues, StatusKind};
    use oteryn_gameplay_foundation::foundation::condition::{
        ApplicationFacts, ConditionDefinition, ConditionSourceKind,
    };
    use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};
    let version: String = sqlx::query_scalar("SELECT current_setting('server_version')")
        .fetch_one(&h.pool)
        .await?;
    eprintln!("POSTGRES_DATABASE_READY qm48_mammoth version={version}");
    let actor = admitted.runtime_actor.ok_or("actor")?;
    let session = admitted.game_session_id;
    let key =
        oteryn_world_bundle::bundle::placement_key(AT.floor, AT.x, AT.y, 1).ok_or("mammoth key")?;
    let mut placement = owner
        .bundle_map()
        .ok_or("map")?
        .overlay
        .base()
        .digest()
        .to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: 0,
    };
    let payload =
        oteryn_protocol_oteryn::world_object::encode_use_intent(&target).map_err(debug)?;
    let apply = |now, duration_ms| -> TestResult<_> {
        Ok((
            ConditionDefinition::new(
                "qm48.mead.drunk",
                1,
                ConditionValues::TimedStatus {
                    kind: StatusKind::Drunk,
                    duration_ms,
                },
            )
            .ok_or("definition")?,
            now,
        ))
    };
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(3))
        .ok_or("clock")?;
    for command in 1..=4 {
        owner.clock_origin = owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(1))
            .ok_or("world action clock")?;
        if command > 1 {
            let now = owner.owner_now().get();
            let (definition, at) = apply(
                if command == 2 {
                    now.saturating_sub(2_000_000)
                } else {
                    now
                },
                if command == 2 { 1_000 } else { 10_000 },
            )?;
            let root = GameplayDecisionRoot::from_bytes([7; 32]);
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            let conditions = &mut states
                .get_mut(&runtime, actor, session)
                .ok_or("state")?
                .conditions;
            conditions
                .apply(
                    &definition,
                    Some("mead".into()),
                    ConditionSourceKind::SelfUse,
                    &[],
                    &ApplicationFacts {
                        now: at,
                        base_speed: 220,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes([u8::try_from(command)?; 16]),
                    },
                )
                .map_err(debug)?;
            if command == 3 {
                conditions.remove_type(ConditionType::Status(StatusKind::Drunk));
            }
        }
        if lose_ack && command == 4 {
            owner
                .states
                .quest_callbacks
                .interrupt_after_commit
                .store(true, std::sync::atomic::Ordering::Release);
            assert!(
                super::item_craft_fixtures::exchange(owner, *admitted, command, &payload, None)
                    .await
                    .is_err(),
                "the interrupted USE must leave its wire acknowledgement pending"
            );
            let map = owner.bundle_map().ok_or("map")?;
            assert!(owner.has_pending_quest_callback(session));
            let count: i64 = sqlx::query_scalar(
                "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
            )
            .bind(KEY)
            .fetch_one(&h.pool)
            .await?;
            assert_eq!(count, 1, "the push committed before the interruption");
            assert_eq!(map.facts.object_revision(key), 0);
            assert_eq!(map.facts.next_movement_decay_time(), None);
            assert!(owner.reconcile_quest_callbacks(session).await);
            assert!(!owner.has_pending_quest_callback(session));
            assert!(owner.reconcile_quest_callbacks(session).await);
            break;
        }
        let reply = super::quest_world_callbacks_fixtures::wire(
            owner,
            admitted,
            command,
            2,
            payload.clone(),
        )
        .await?;
        let result =
            oteryn_protocol_oteryn::world_object::decode_use_result(&reply).map_err(debug)?;
        assert_eq!(
            result,
            if command == 4 {
                UseDisposition::Committed
            } else {
                UseDisposition::Rejected
            },
            "command {command}"
        );
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1",
        )
        .bind(KEY)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(receipts, i64::from(command == 4));
    }
    let rows: Vec<(String, i64)> = sqlx::query_as("SELECT track_key,value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key IN ($2,$3) ORDER BY track_key")
        .bind(super::fixture::id(41).as_slice()).bind(MISSION).bind(barbarian_mead::TRACKS[0]).fetch_all(&h.pool).await?;
    assert_eq!(
        rows,
        vec![(MISSION.into(), 2), (barbarian_mead::TRACKS[0].into(), 7)]
    );
    if !lose_ack {
        let runtime = owner.runtime.lock().await;
        owner
            .states
            .spell_states
            .lock()
            .await
            .get_mut(&runtime, actor, session)
            .ok_or("state")?
            .conditions
            .cleanse_negative();
        drop(runtime);
        let replay =
            super::quest_world_callbacks_fixtures::wire(owner, admitted, 4, 2, payload).await?;
        assert_eq!(
            oteryn_protocol_oteryn::world_object::decode_use_result(&replay).map_err(debug)?,
            UseDisposition::Committed
        );
    }
    let map = owner.bundle_map().ok_or("map")?;
    assert_eq!(map.facts.object_revision(key), 1);
    assert_eq!(map.facts.expire_movement_items(owner.owner_now().get()), 0);
    let decay_due = map
        .facts
        .next_movement_decay_time()
        .ok_or("mammoth decay")?;
    assert_eq!(map.facts.expire_movement_items(decay_due - 1), 0);
    assert_eq!(map.facts.expire_movement_items(decay_due), 1);
    let (position, ordinal) = crate::map::view::placement_of(key).ok_or("mammoth placement")?;
    assert_eq!(
        map.facts
            .base_entry(position, ordinal, 7176)
            .map(|item| item.appearance_id),
        Some(7176)
    );
    let effects_before = map.facts.movement_effects_since(0);
    let cue_due = map
        .facts
        .next_movement_decay_time()
        .ok_or("mammoth sleep cue")?;
    assert!(cue_due >= decay_due + 55_000_000);
    assert_eq!(map.facts.expire_movement_items(cue_due - 1), 0);
    assert_eq!(map.facts.expire_movement_items(cue_due), 1);
    let effects_after = map.facts.movement_effects_since(0);
    assert_eq!(effects_after.len(), effects_before.len() + 1);
    assert_eq!(
        effects_before.last().map(|&(_, p, effect)| (p, effect)),
        Some((position, 33))
    );
    assert_eq!(
        effects_after.last().map(|&(_, p, effect)| (p, effect)),
        Some((position, 33))
    );
    assert_eq!(map.facts.next_movement_decay_time(), None);
    Ok(())
}

/// Only external NPC progress is arranged: the production callback and its bound
/// transition remain byte-for-byte unchanged, including the live actor admission.
pub(super) fn catalogue(
    original: &oteryn_gameplay_quests::quest::QuestStateCatalogue,
    callback: &oteryn_gameplay_quests::quest::world_callbacks::Callback,
) -> TestResult<oteryn_gameplay_quests::quest::QuestStateCatalogue> {
    use oteryn_gameplay_quests::quest::*;
    let mut tracks = callback
        .storage
        .iter()
        .zip([6, 1])
        .map(|(state, accepted)| {
            let mut track = original
                .track(&state.track)
                .cloned()
                .ok_or("mammoth track")?;
            track.initial = accepted;
            Ok(track)
        })
        .collect::<Result<Vec<_>, &str>>()?;
    tracks.push(QuestTrack {
        key: barbarian_mead::TRACKS[2].into(),
        quest: callback.quest.clone(),
        initial: 9,
        min: 0,
        max: 9,
    });
    QuestStateCatalogue::new(
        original.content_revision(),
        tracks,
        vec![
            original
                .transition(&callback.key)
                .ok_or("mammoth transition")?
                .clone(),
        ],
    )
    .map_err(debug)
}
