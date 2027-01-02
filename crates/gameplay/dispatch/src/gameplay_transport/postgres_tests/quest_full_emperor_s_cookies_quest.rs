//! Crystal 201189f8 chest.lua:394–419 and door_key.lua:120–129, Fandom's
//! direct return to the barracks. Only the distant approaches are positioned.
use super::{
    TestResult,
    explorer_society_journey_fixtures::{allow_next_action, relocate},
    fixture::{debug, id},
    mintwallin_cyclops_quest_journey_fixtures::{Journey, Route, cell, run_journey},
    quest_catalogue_chests_fixtures::{CatalogueChest, cases_including},
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_quests::quest::world_callbacks::{Callback, Position};
use oteryn_protocol_oteryn::{
    world_object::{
        MapUseTarget,
        UseDisposition::{self, Committed, KeyMismatch, Locked, NothingToUse},
        UseIntent, UseTarget, encode_item_use_intent,
    },
    world_spatial::StepDirection::{East, North, South, West},
};
use std::{num::NonZeroU64, time::Instant};

const QUEST: &str = "oteryn:quest.emperor_s_cookies_quest";
const CLAIMS: [&str; 3] = [
    "oteryn:reward-claim.quest.key.id3800",
    "oteryn:reward-claim.quest.u6_1.emperors_cookies.rewards.cookies",
    "oteryn:reward-claim.quest.key.id3802",
];
const KEY: &str = "oteryn:item.tibia.i2970";
const BAG: &str = "oteryn:item.tibia.i2853";
const COOKIE: &str = "oteryn:item.tibia.i3598";

#[test]
fn emperors_cookies_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "emperors-cookies",
        256 << 20,
        journey,
    );
    eprintln!(
        "POSTGRES_CASE_COMPLETED emperors_cookies duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

#[derive(serde::Deserialize)]
struct Door {
    position: [u16; 3],
    item: u16,
    value: u16,
}

fn journey() -> TestResult {
    let entry =
        super::quest_world_callbacks_fixtures::callback("m01b/emperor-s-cookies/s1/id3800")?;
    assert_eq!(entry.quest, QUEST);
    let passage = entry.selector.position.ok_or("passage")?;
    let cases = cases_including(|key| CLAIMS.contains(&key))?;
    let chest = |key: &str| {
        cases
            .iter()
            .find(|c| c.claim == key && c.servable)
            .ok_or("quest chest")
    };
    let first = chest(CLAIMS[0])?;
    let cookies = chest(CLAIMS[1])?;
    let last = chest(CLAIMS[2])?;
    #[derive(serde::Deserialize)]
    struct Capture {
        bindings: Vec<Door>,
    }
    let doors: Capture = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../tools/content-schema/world-authoring/samples/quest-key-door-bindings.json"
    )))?;
    let door = |number| -> TestResult<_> {
        let d = doors
            .bindings
            .iter()
            .find(|d| d.value == number)
            .ok_or("key door")?;
        let [x, y, z] = d.position;
        Ok((cell(x, y, -i8::try_from(z)?), d.item))
    };
    let (room, room_item) = door(3800)?;
    let (barracks, barracks_item) = door(3801)?;
    run_journey(
        Route {
            name: "emperors_cookies",
            quest: QUEST,
            claim: CLAIMS[2],
            reward: (KEY, 1),
            bounds: [
                cell(last.position.0 - 1, cookies.position.1 - 1, barracks.floor),
                cell(cookies.position.0 + 1, barracks.y + 1, passage.floor),
            ],
            start: cell(passage.x, passage.y - 1, passage.floor),
            ground_loot: &[],
            level: None,
            tools: &[],
        },
        async |j| {
            j.walk(&[South]).await?;
            j.assert_at(cell(passage.x, passage.y, passage.floor))
                .await?;
            check(j, &entry, 0).await?;
            claim(j, first, Committed).await?;
            check(j, &entry, 1).await?;

            relocate(
                &j.owner,
                &j.admitted,
                Position {
                    x: room.x,
                    y: room.y + 1,
                    floor: room.floor,
                },
            )
            .await?;
            let ordinal = object(j, room, room_item)?;
            j.use_at(room, ordinal, Locked).await?;
            assert_eq!(use_key(j, room, ordinal, 0).await?, Committed);
            j.walk(&[North, North, East, East]).await?;
            check(j, &entry, 1).await?;
            claim(j, cookies, Committed).await?;
            check(j, &entry, 2).await?;

            relocate(
                &j.owner,
                &j.admitted,
                Position {
                    x: barracks.x + 1,
                    y: barracks.y,
                    floor: barracks.floor,
                },
            )
            .await?;
            let ordinal = object(j, barracks, barracks_item)?;
            // Only 3800 is in the main backpack. The bag's key is still nested.
            assert_eq!(use_key(j, barracks, ordinal, 0).await?, KeyMismatch);
            assert!(!j.world.enterable(barracks));
            take_key(j).await?;
            // Both copper keys now project the same definition. Handle order
            // is not a key number, so try the other handle only on mismatch.
            let mut outcome = use_key(j, barracks, ordinal, 0).await?;
            if outcome == KeyMismatch {
                assert!(!j.world.enterable(barracks));
                outcome = use_key(j, barracks, ordinal, 1).await?;
            }
            assert_eq!(outcome, Committed);
            j.walk(&[West, West, North, North]).await?;
            claim(j, last, Committed).await?;
            check(j, &entry, 3).await?;
            claim(j, last, NothingToUse).await?;
            check(j, &entry, 3).await
        },
    )
}

fn object(j: &Journey<'_, '_, '_>, at: TilePos, item: u16) -> TestResult<u8> {
    let tile = j
        .world
        .base()
        .tile(at.x, at.y, at.floor)
        .ok_or("source tile")?;
    super::qc_pinned_world::ordinal(tile, item, None)
}

async fn claim(
    j: &mut Journey<'_, '_, '_>,
    chest: &CatalogueChest,
    expected: UseDisposition,
) -> TestResult {
    let (x, y, floor) = chest.position;
    let at = cell(x, y, floor);
    j.use_at(at, object(j, at, chest.appearance)?, expected)
        .await
}

async fn use_key(
    j: &mut Journey<'_, '_, '_>,
    at: TilePos,
    ordinal: u8,
    offset: usize,
) -> TestResult<UseDisposition> {
    let reference = j
        .owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .and_then(|i| i.definition_ref("Item", KEY, "definition-r1"))
        .ok_or("copper key")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(j.target(at, ordinal)?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    allow_next_action(&mut j.owner)?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange_selected(
        &j.owner,
        j.admitted,
        j.admitted.continuity.next_command_id,
        &payload,
        Some(reference),
        offset,
    )
    .await?;
    j.admitted = next;
    Ok(disposition)
}

async fn check(j: &Journey<'_, '_, '_>, entry: &Callback, stage: usize) -> TestResult {
    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let state = j
        .owner
        .root
        .read_character_quest_state(j.owner.character, character)
        .await
        .map_err(debug)?;
    assert_eq!(entry.storage.len(), 2);
    for write in &entry.storage {
        assert_eq!(state.tracks().get(&write.track), Some(&write.set));
    }
    assert_eq!(
        state.states().get(QUEST).is_some_and(|s| s.completed),
        stage == 3
    );
    let catalogue = j.owner.quest_catalogue.as_ref().ok_or("quest catalogue")?;
    let progress: Vec<_> = catalogue
        .completion_tracks(QUEST)
        .map(|track| state.tracks().get(track).copied().unwrap_or_default())
        .collect();
    assert_eq!(progress, [i64::from(stage >= 2), i64::from(stage == 3)]);
    let claims: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims
         WHERE character_id=encode($1,'hex')::uuid ORDER BY claim_production_key LIMIT 4",
    )
    .bind(id(41).as_slice())
    .fetch_all(&j.h.pool)
    .await?;
    let mut expected = CLAIMS[..stage].to_vec();
    expected.sort_unstable();
    assert_eq!(claims, expected);
    let items: Vec<(String, i32, i64, String)> = sqlx::query_as(
        "SELECT i.definition_production_key,coalesce(k.key_number,0),i.quantity::bigint,p.definition_production_key
         FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
         JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1
         LEFT JOIN game_item_keys k USING(item_instance_id)
         JOIN game_item_instances p ON p.item_instance_id=(c.location->>'parent_item_instance_id')::uuid
         ORDER BY 1,2",
    )
    .bind(id(41).as_slice())
    .bind(j.owner.world_id.as_bytes().as_slice())
    .fetch_all(&j.h.pool)
    .await?;
    let pack = "oteryn:item.tibia.i2854";
    let mut rewards = Vec::new();
    if stage >= 1 {
        rewards.push((KEY, 3800, 1, pack));
    }
    if stage >= 2 {
        rewards.extend([
            (BAG, 0, 1, pack),
            (KEY, 3801, 1, if stage == 2 { BAG } else { pack }),
            (COOKIE, 0, 27, BAG),
        ]);
    }
    if stage == 3 {
        rewards.push((KEY, 3802, 1, pack));
    }
    rewards.sort_unstable();
    assert_eq!(
        items
            .iter()
            .map(|(k, n, q, p)| (k.as_str(), *n, *q, p.as_str()))
            .collect::<Vec<_>>(),
        rewards
    );
    Ok(())
}

async fn take_key(j: &Journey<'_, '_, '_>) -> TestResult {
    let (owner, admitted, h) = (&j.owner, &j.admitted, j.h);
    use crate::gameplay_transport::{
        connection::{FreshAdmissionAuthority, UseCommand},
        item_move::{LoopMove, LoopMoveResult, LoopTarget},
        item_view::ItemKey,
    };

    let key: Vec<u8> = sqlx::query_scalar(
        "SELECT uuid_send(k.item_instance_id)
         FROM game_quest_callback_carried(encode($1,'hex')::uuid, encode($2,'hex')::uuid) c
         JOIN game_item_keys k ON k.item_instance_id=c.item
         JOIN game_item_instances bag
           ON bag.item_instance_id=(c.location->>'parent_item_instance_id')::uuid
         WHERE c.kind='nested' AND k.key_number=3801
           AND bag.definition_production_key='oteryn:item.tibia.i2853'",
    )
    .bind(id(41).as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .fetch_one(&h.pool)
    .await?;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "barracks key fence")?
        .ok_or("barracks key fence")?;
    assert_eq!(
        owner
            .move_loop_item(
                admitted.runtime_actor.ok_or("barracks key actor")?,
                UseCommand {
                    game_session_id: admitted.game_session_id,
                    command_id: 90_002,
                    item_fence: Some(fence.item_fence()),
                },
                LoopMove {
                    item: ItemKey::Instance(key.try_into().map_err(|_| "barracks key identity")?),
                    count: None,
                    target: LoopTarget::MainBackpack,
                    slot: None,
                },
            )
            .await,
        LoopMoveResult::Committed,
        "the key from Emperor's bag is reachable through normal inventory custody"
    );
    Ok(())
}
