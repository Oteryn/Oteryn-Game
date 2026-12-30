//! Scheduled invasion on the pinned coast. Prepare Premium, starter backpack and
//! reset metadata. Install the event NPC and project the scheduler's map objects
//! for the observed World stage. No inventory inputs or quest progress are seeded.
use super::engworldchg_journals_fixtures::value;
use super::fixture::{Harness, debug, id};
use super::full_world_support::position;
use super::item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands};
use super::quest_world_callbacks_fixtures::{local, wire};
use super::{AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult};
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
    item_ref_admission::NativeItemWeights,
    last_position::AdmissionPosition,
    quest_callbacks::tile,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    loader::load_embedded_quest_state,
    nimmersatt as raid,
    world_callbacks::{Callback, Position},
};
use oteryn_gameplay_world::map::view::MapFacts;
use oteryn_gameplay_world_change::counter::{CounterKind, CounterState};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, decode_use_result,
    encode_item_use_intent, encode_use_intent,
};
use std::{num::NonZeroU64, sync::Arc, time::Duration};
const KIND: CounterKind = CounterKind::Nimmersatt;

#[test]
fn invasion_to_bottled_breath() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let started = std::time::Instant::now();
    let result = super::kill_reward_e2e_fixtures::scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "nimmersatt_lair", false, false).await?;
        let result = play(&h).await;
        h.cleanup().await?;
        result
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED {} duration={:?} success={}",
        raid::QUEST,
        started.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let request = super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native gameplay")?;

    let callbacks = raid::callbacks()?;
    let find = |key: &str| {
        callbacks
            .iter()
            .find(|c| c.key == key)
            .ok_or("raid callback")
    };
    let (snow, wall, claim, exit) = (
        find(raid::SNOW)?,
        find(raid::WALL)?,
        find(raid::CLAIM)?,
        find(raid::RETURN)?,
    );
    let start = exit.teleport.ok_or("Carlin return")?;
    let contacts: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/npcs/event-presence.json"
    )))?;
    let row = contacts["contacts"]
        .as_array()
        .ok_or("contacts")?
        .iter()
        .find(|r| r[0] == KIND.key())
        .ok_or("event ferryman")?;
    let npc = row[1].as_str().ok_or("ferryman")?;
    let coast = Position {
        x: serde_json::from_value(row[2].clone())?,
        y: serde_json::from_value(row[3].clone())?,
        floor: serde_json::from_value(row[4].clone())?,
    };
    let [route]: [serde_json::Value; 1] =
        serde_json::from_str(crate::content::npc_catalogue::travel::NIMMERSATT_PASSAGE)?;
    let arrival = Position {
        x: serde_json::from_value(route["x"].clone())?,
        y: serde_json::from_value(route["y"].clone())?,
        floor: -serde_json::from_value::<i8>(route["floor"].clone())?,
    };
    let world = super::qc_pinned_world::crop(
        native,
        start,
        &[coast, arrival, at(snow)?, at(wall)?, at(claim)?, at(exit)?],
    )?;
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        world_id,
        &cells,
    )?;
    let origin = local(start);
    let frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut deps = Dependencies::with_content_and_capacity(
        pin,
        room.clone(),
        native.spell_book().clone(),
        64,
    )?;
    deps.combat_room = Some(room);
    {
        let mut runtime = deps.runtime.lock().await;
        runtime.use_classic_creature_deaths().map_err(debug)?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        runtime
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
    }

    let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium = SpellPremiumCoordinator::new(
        consumer,
        Some(clock),
        Some(activation),
        Some(h.root.clone()),
    );
    let lowered = load_embedded_quest_state("content-1").map_err(debug)?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(lowered.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);

    let mut a = deps.admitted;
    a.first_entry = FirstEntryOutcome::Positioned;
    a.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 13, 15, 16, 18])
            .ok_or("raid capabilities")?;
    let first = owner
        .current_quest_fence(a.game_session_id)
        .await
        .map_err(debug)?
        .ok_or("fresh fence")?;
    a.item_fence = Some(first.item_fence());
    deps.bind_lease(first.item_fence()).await?;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice())
        .bind(frame.as_slice()).execute(&h.pool).await?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &first.item_fence(),
            generation.identity().server_artifact_digest(),
            request.operation(),
        )
        .await
        .map_err(debug)?;
    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &first.item_fence(),
            &NativeItemWeights(native),
            &StarterTemplate {
                definition: TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut a).await;
    owner.admit_premium(id(40), a.game_session_id);
    owner.admit_quest_session(&a).await;
    deps.initialize(&owner).await;
    assert!(owner.track_restored(
        a.game_session_id,
        deps.actor,
        &AdmissionPosition::FirstLogin,
        first
    ));

    let epoch = (1..=366)
        .find(|&day| CounterState::new(KIND, day, false).stage == 1)
        .ok_or("no invasion in first year")?;
    owner.reset_epoch = epoch;
    super::world_journey_day::publish(h, world_id, epoch).await?;
    assert_eq!(counter(h, KIND).await?.stage, 1);
    let [actor] =
        super::classic_quests_fixtures::install_positions(&owner, &a, [npc], [coast]).await?;
    assert_eq!(position(&owner, deps.actor).await?, local(start));
    for (cmd, word) in (1000..).zip(["hi", route["keyword"].as_str().ok_or("passage")?, "yes"]) {
        super::classic_quests_fixtures::talk(&mut owner, &a, actor, cmd, word).await?;
    }
    assert_eq!(position(&owner, deps.actor).await?, local(arrival));
    let map = owner.bundle_map().ok_or("map")?;
    for c in [snow, wall] {
        assert!(
            map.facts
                .create_world_change_callback_item(tile(at(c)?), appearance(c)?)
        );
    }
    let supply = snow.effects.item_reward.as_ref().ok_or("snowballs")?;
    let reward = claim.effects.item_reward.as_ref().ok_or("bottle")?;
    let input = wall.item_on_target.as_ref().ok_or("wall tool")?;
    assert_eq!(input.item, supply.item);
    let carried = |item: &str| {
        let key = item.to_owned();
        async move {
            sqlx::query_scalar::<_,i64>("SELECT COALESCE(sum(quantity),0)::bigint FROM game_item_instances WHERE definition_production_key=$1").bind(key).fetch_one(&h.pool).await
        }
    };
    assert_eq!(carried(&supply.item).await?, 0);
    assert_eq!(carried(&reward.item).await?, 0);
    assert_eq!(
        use_object(&mut owner, &mut a, snow).await?,
        UseDisposition::Committed
    );
    assert_eq!(value(h, &snow.storage[0].track).await?, snow.storage[0].set);
    assert_eq!(carried(&supply.item).await?, i64::from(supply.count));
    assert_eq!(
        use_object(&mut owner, &mut a, snow).await?,
        UseDisposition::Rejected
    );
    // A live handle for the drift cannot stand in for the wall.
    let mut wrong_target = wall.clone();
    wrong_target.selector = snow.selector.clone();
    assert_eq!(
        use_object(&mut owner, &mut a, &wrong_target).await?,
        UseDisposition::Rejected
    );
    assert_eq!(carried(&supply.item).await?, i64::from(supply.count));
    assert_eq!(counter(h, KIND).await?.counts[0], 0);
    let approach = Position {
        y: arrival.y,
        ..at(wall)?
    };
    super::classic_quests_fixtures::travel(&owner, &a, approach).await?;
    assert_eq!(
        use_object(&mut owner, &mut a, claim).await?,
        UseDisposition::NothingToUse,
        "the bottle appears only after the wall falls"
    );
    completed(h, claim, false).await?;
    let hits = supply.count / input.count;
    for hit in 1..=hits {
        assert_eq!(
            use_object(&mut owner, &mut a, wall).await?,
            UseDisposition::Committed,
            "hit {hit}"
        );
        let state = counter(h, KIND).await?;
        assert_eq!(state.counts[0], u64::from(hit));
        assert_eq!(state.stage, if hit == hits { 2 } else { 1 });
        assert_eq!(
            carried(&supply.item).await?,
            i64::from(supply.count - hit * input.count)
        );
    }
    assert_eq!(value(h, &wall.storage[0].track).await?, wall.storage[0].set);
    let map = owner.bundle_map().ok_or("map")?;
    for c in [snow, wall] {
        let key = key(c)?;
        assert!(
            map.facts
                .remove_world_change_callback_item(key, map.facts.object_revision(key))
        );
    }
    assert!(
        map.facts
            .create_world_change_callback_item(tile(at(claim)?), appearance(claim)?)
    );
    assert_eq!(carried(&reward.item).await?, 0);
    for expected in [UseDisposition::Committed, UseDisposition::Rejected] {
        assert_eq!(use_object(&mut owner, &mut a, claim).await?, expected);
        assert_eq!(carried(&reward.item).await?, i64::from(reward.count));
        assert_eq!(
            value(h, &claim.storage[0].track).await?,
            claim.storage[0].set
        );
        completed(h, claim, true).await?;
    }
    Ok(())
}

fn at(c: &Callback) -> TestResult<Position> {
    Ok(c.selector.position.ok_or("raid position")?)
}
fn appearance(c: &Callback) -> TestResult<u16> {
    Ok(c.selector.appearance.ok_or("raid appearance")?)
}
fn key(c: &Callback) -> TestResult<u64> {
    let p = at(c)?;
    Ok(
        oteryn_gameplay_items::event_planting::world_change_item_key(
            appearance(c)?,
            p.x,
            p.y,
            u8::try_from(-p.floor)?,
        )
        .ok_or("raid key")?,
    )
}
async fn use_object(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    a: &mut AdmittedSession,
    c: &Callback,
) -> TestResult<UseDisposition> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    let map = owner.bundle_map().ok_or("map")?;
    let key = key(c)?;
    let mut placement = map.overlay.base().digest().to_vec();
    placement.extend_from_slice(&key.to_be_bytes());
    let target = WorldObjectTarget {
        placement,
        expected_revision: map.facts.object_revision(key),
    };
    let cmd = a.continuity.next_command_id;
    let Some(input) = &c.item_on_target else {
        let reply = wire(owner, a, cmd, 2, encode_use_intent(&target).map_err(debug)?).await?;
        return decode_use_result(&reply).map_err(debug);
    };
    let index = owner
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let definition = index
        .definition_ref(
            "Item",
            &input.item,
            index.revision(&input.item).ok_or("snowball revision")?,
        )
        .ok_or("snowball")?;
    let payload = encode_item_use_intent(&UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("wall handle")?)),
        use_with_position: None,
    })
    .map_err(debug)?;
    // An added map object is a handle of the shown map. The fixture reads both handles.
    let pos = local(at(c)?);
    let operands = ExchangeOperands {
        current_source: Some(definition),
        selected_target: Some(SelectedTarget::OnMap(
            pos.x,
            pos.y,
            pos.floor,
            appearance(c)?,
        )),
        ..Default::default()
    };
    let (next, result, actual) = exchange_with_operands(owner, *a, cmd, &payload, operands).await?;
    *a = next;
    if result == UseDisposition::Committed {
        // Replay the original handles even when the last hit exhausted the stack.
        let (after, replay, _) =
            super::item_craft_fixtures::exchange(owner, *a, cmd, &actual, None).await?;
        assert_eq!(replay, UseDisposition::Committed);
        *a = after;
    }
    Ok(result)
}
async fn counter(
    h: &Harness,
    kind: CounterKind,
) -> TestResult<oteryn_gameplay_world_change::counter::CounterState> {
    let sqlx::types::Json(state) =
        sqlx::query_scalar("SELECT state FROM game_world_change_counters WHERE change_key=$1")
            .bind(kind.key())
            .fetch_one(&h.pool)
            .await?;
    Ok(state)
}

async fn completed(h: &Harness, a: &Callback, done: bool) -> TestResult {
    let state: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_character_quest_states
                 WHERE quest_key=$1 AND completed_character_revision IS NOT NULL),
                (SELECT count(*) FROM game_character_quest_receipts
                 WHERE quest_key=$1 AND completes)",
    )
    .bind(&a.quest)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(state, (i64::from(done), i64::from(done)), "{}", a.quest);
    Ok(())
}
