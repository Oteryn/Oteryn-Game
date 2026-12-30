//! Rookgaard's key cache, numbered door, hidden lever and two corpse rewards.

use super::katana_quest_journey_fixtures as journey;

use std::num::NonZeroU64;

use super::annihilator_route_fixtures::{step, use_target};
use super::fixture::{Harness, debug, id};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::map::{boot::BundleWorld, view::placement_key};
use journey::tile;
use oteryn_protocol_oteryn::quest_log::{QuestLogQuery, QuestLogView};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection::{East, West};

const QUEST: &str = "oteryn:quest.katana_quest";
const KEY: &str = "oteryn:reward-claim.quest.key.id4603";
const HELMET: &str = "oteryn:reward-claim.kv.katanacorpse1";
const KATANA: &str = "oteryn:reward-claim.kv.katanacorpse2";
const ENTRY: &str = "oteryn:quest-progress/chosen-source/katana_quest/s1";
const CORPSES: [&str; 2] = [
    "oteryn:quest-progress/kv/katanacorpse1/claimed",
    "oteryn:quest-progress/kv/katanacorpse2/claimed",
];

#[test]
fn katana_quest_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "katana_quest_journey", false, false)
            .await?;
        eprintln!("POSTGRES_CASE_STARTED katana_quest_full_journey");
        super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, async |h| {
            journey::play(h, exercise).await
        })
        .await?;
        eprintln!("POSTGRES_CASE_COMPLETED katana_quest_full_journey");
        Ok(())
    })
}

async fn exercise(
    h: &Harness,
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    world: &BundleWorld,
) -> TestResult {
    let claims = crate::content::world_reward_claims::bind_embedded_reward_claims(
        world.base().as_ref(),
        &|_| true,
    )?;
    let claim = |key| -> TestResult<&_> {
        let entry = claims
            .served
            .iter()
            .find(|entry| entry.key.as_str() == key)
            .ok_or_else(|| format!("missing canonical Katana claim {key}"))?;
        let [placement] = entry.placements.as_slice() else {
            return Err(format!("Katana claim {key} must have one source placement").into());
        };
        Ok(placement)
    };
    let key = claim(KEY)?;
    let helmet = claim(HELMET)?;
    let katana = claim(KATANA)?;
    assert_eq!(key.placement.key_number, Some(4603));
    assert_progress(h, owner, admitted, false, &[]).await?;
    step(owner, admitted, West).await?;
    assert_progress(h, owner, admitted, true, &[]).await?;
    let cache = journey::target(world, key.bundle_placement_key);
    assert_eq!(
        use_target(owner, admitted, &cache).await?,
        UseDisposition::Committed
    );
    assert_progress(h, owner, admitted, true, &[KEY]).await?;
    assert_eq!(
        use_target(owner, admitted, &cache).await?,
        UseDisposition::NothingToUse
    );

    journey::walk(owner, admitted, tile(32178, 32149, -10)).await?;
    let gate = tile(32179, 32149, -10);
    assert!(!world.enterable(gate), "numbered gate begins locked");
    let lock_key = placement_key(gate, 1).ok_or("key 4603 door placement")?;
    let lock = journey::target(world, lock_key);
    let key_definition = owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .and_then(|native| native.item_index())
        .and_then(|index| index.definition_ref("Item", "oteryn:item.tibia.i2969", "definition-r1"))
        .ok_or("key 4603 item definition")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Object(lock)),
        use_with_position: None,
    })
    .map_err(debug)?;
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    let (next, disposition, _) = super::item_craft_fixtures::exchange(
        owner,
        *admitted,
        admitted.continuity.next_command_id,
        &payload,
        Some(key_definition),
    )
    .await?;
    *admitted = next;
    assert_eq!(disposition, UseDisposition::Committed);
    assert!(world.enterable(gate), "key 4603 opens the numbered gate");
    step(owner, admitted, East).await?;
    assert_progress(h, owner, admitted, true, &[KEY]).await?;

    let lever = super::classic_katana_lever_fixtures::LEVER;
    journey::walk(owner, admitted, tile(lever.x, lever.y + 1, lever.floor)).await?;
    let reward_door = tile(32177, 32148, -11);
    assert!(!world.enterable(reward_door));
    let lever_approach = tile(lever.x, lever.y + 1, lever.floor);
    let lever_key = placement_key(tile(lever.x, lever.y, lever.floor), 1).ok_or("lever")?;
    let lever = journey::target(
        world,
        placement_key(tile(lever.x, lever.y, lever.floor), 1).ok_or("hidden lever placement")?,
    );
    assert_eq!(
        use_target(owner, admitted, &lever).await?,
        UseDisposition::Committed
    );
    assert!(world.enterable(reward_door));
    journey::walk(owner, admitted, tile(32178, 32148, -11)).await?;
    let door_key = placement_key(reward_door, 1).ok_or("door")?;
    let door = journey::target(world, door_key);
    assert_eq!(door.expected_revision, 1);
    assert_eq!(
        use_target(owner, admitted, &door).await?,
        UseDisposition::Committed
    );
    assert!(
        !world.enterable(reward_door),
        "direct close restores collision"
    );
    assert_eq!(
        use_target(owner, admitted, &door).await?,
        UseDisposition::StaleState
    );
    assert!(!world.enterable(reward_door));
    journey::walk(owner, admitted, lever_approach).await?;
    let reset = journey::target(world, lever_key);
    assert_eq!(reset.expected_revision, 2);
    assert_eq!(
        use_target(owner, admitted, &reset).await?,
        UseDisposition::Committed
    );
    assert!(world.enterable(reward_door));
    journey::walk(owner, admitted, tile(32178, 32148, -11)).await?;
    step(owner, admitted, West).await?;
    assert_progress(h, owner, admitted, true, &[KEY]).await?;

    let mut claimed = vec![KEY];
    for (name, chest) in [(HELMET, helmet), (KATANA, katana)] {
        journey::walk(
            owner,
            admitted,
            tile(chest.cell.x, chest.cell.y - 1, chest.cell.floor),
        )
        .await?;
        let target = journey::target(world, chest.bundle_placement_key);
        assert_eq!(
            use_target(owner, admitted, &target).await?,
            UseDisposition::Committed
        );
        claimed.push(name);
        assert_progress(h, owner, admitted, true, &claimed).await?;
        assert_eq!(
            use_target(owner, admitted, &target).await?,
            UseDisposition::NothingToUse
        );
    }

    let items = carried(h, owner).await?;
    journey::relog(h, owner, admitted).await?;
    assert_progress(h, owner, admitted, true, &claimed).await?;
    assert_eq!(
        carried(h, owner).await?,
        items,
        "relog keeps the exact same item instances"
    );
    let target = journey::target(world, katana.bundle_placement_key);
    assert_eq!(
        use_target(owner, admitted, &target).await?,
        UseDisposition::NothingToUse
    );
    assert_progress(h, owner, admitted, true, &claimed).await?;
    assert_eq!(
        carried(h, owner).await?,
        items,
        "refused USE mints no replacement"
    );
    Ok(())
}

async fn carried(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
) -> TestResult<Vec<(Vec<u8>, String, i64, i32)>> {
    Ok(sqlx::query_as(
        "SELECT uuid_send(i.item_instance_id), i.definition_production_key, i.quantity,
                coalesce(k.key_number, 0)
         FROM game_item_container_entries e JOIN game_item_instances i USING(item_instance_id)
         LEFT JOIN game_item_keys k USING(item_instance_id)
         WHERE e.character_id=encode($1,'hex')::uuid AND i.world_id=encode($2,'hex')::uuid
         ORDER BY i.definition_production_key, i.item_instance_id LIMIT 4",
    )
    .bind(id(41).as_slice())
    .bind(owner.world_id.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?)
}

async fn assert_progress(
    h: &Harness,
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    entered: bool,
    claims: &[&str],
) -> TestResult {
    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let state = h
        .root
        .read_character_quest_state(owner.character, character)
        .await
        .map_err(debug)?;
    assert_eq!(state.tracks().get(ENTRY).copied(), entered.then_some(1));
    for (track, claim) in CORPSES.into_iter().zip([HELMET, KATANA]) {
        assert_eq!(
            state.tracks().get(track).copied(),
            claims.contains(&claim).then_some(1)
        );
    }
    assert_eq!(
        state.states().get(QUEST).is_some_and(|row| row.completed),
        claims.len() == 3
    );
    let actual: Vec<String> = sqlx::query_scalar(
        "SELECT claim_production_key FROM game_reward_claims WHERE character_id=encode($1,'hex')::uuid
         ORDER BY claim_production_key LIMIT 4",
    ).bind(character.as_bytes().as_slice()).fetch_all(&h.pool).await?;
    let mut expected = claims.to_vec();
    expected.sort_unstable();
    assert_eq!(actual, expected);
    let receipts: Vec<Vec<u8>> = sqlx::query_scalar(
        "SELECT uuid_send(item_instance_id) FROM game_reward_claim_mint_receipts
         WHERE character_id=encode($1,'hex')::uuid ORDER BY item_instance_id LIMIT 4",
    )
    .bind(character.as_bytes().as_slice())
    .fetch_all(&h.pool)
    .await?;
    let items = carried(h, owner).await?;
    let mut instances: Vec<_> = items.iter().map(|(id, _, _, _)| id.clone()).collect();
    instances.sort_unstable();
    assert_eq!(receipts, instances, "every reward mint remains in custody");
    let actual: Vec<_> = items
        .iter()
        .map(|(_, item, count, number)| (item.as_str(), *count, *number))
        .collect();
    let expected: Vec<_> = [
        (KEY, ("oteryn:item.tibia.i2969", 1, 4603)),
        (KATANA, ("oteryn:item.tibia.i3300", 1, 0)),
        (HELMET, ("oteryn:item.tibia.i3367", 1, 0)),
    ]
    .into_iter()
    .filter_map(|(claim, item)| claims.contains(&claim).then_some(item))
    .collect();
    assert_eq!(actual, expected);
    // The Katana source quest is classified as reward-only and stays hidden.
    assert_eq!(
        journey::journal(owner, admitted, QuestLogQuery::ListOnly).await?,
        QuestLogView::List(Vec::new())
    );
    Ok(())
}
