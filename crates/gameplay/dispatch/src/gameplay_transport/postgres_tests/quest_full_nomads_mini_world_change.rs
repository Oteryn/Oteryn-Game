//! One Premium character across three committed server saves. Only travel and reset dates are arranged.
use super::engworldchg_journals_fixtures::{step, use_marker};
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::quest_world_callbacks_fixtures::local;
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::world_event::changes;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_protocol_oteryn::world_object::UseDisposition;
use oteryn_protocol_oteryn::world_spatial::StepDirection::West;
use std::collections::BTreeMap;
use std::time::Instant;

#[test]
fn nomads_mini_world_change_full_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h = Harness::create_with_admission_seed(admin, "nomads_journey", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED nomads_mini_world_change_full_journey duration={:?}",
        start.elapsed()
    );
    Ok(())
}
fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .position
        .ok_or_else(|| "callback position".into())
}
fn east(p: Position) -> Position {
    Position { x: p.x + 1, ..p }
}

// Keep the three active tile pairs in one native map crop set. The committed
// daily choice still gates every step and use in the durable callback owner.
fn camps(
    native: &crate::content::native_gameplay::NativeGameplayState,
    route: &[&Callback],
) -> TestResult<crate::map::boot::BundleWorld> {
    use super::l6_world_pickups_fixtures::{NativeCrop, native_scene_with_tile_edit};
    use oteryn_world_bundle::sector;
    let group = oteryn_gameplay_world_change::variants::nomads(None)?.group;
    let mut crops = Vec::new();
    let mut tiles = BTreeMap::new();
    for pair in route.as_chunks::<2>().0 {
        let p = at(pair[0])?;
        let start = east(p);
        let key = pair[0]
            .world_change
            .as_deref()
            .and_then(|s| s.strip_prefix("nomads/"))
            .ok_or("camp")?;
        let camp = group
            .variants
            .iter()
            .find(|v| v.key == key)
            .ok_or("variant")?;
        for c in pair {
            let pos = at(c)?;
            let t = camp
                .tiles
                .iter()
                .find(|t| t.position == (pos.x, pos.y, -pos.floor))
                .ok_or("active camp tile")?;
            tiles.insert((pos.x, pos.y), t);
        }
        crops.push(NativeCrop {
            bytes: include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../content/world/placements/region-z07-x129-y127.b3"
            )),
            region: (p.floor.unsigned_abs(), p.x / 256, p.y / 256),
            bounds: (p.x - 1, p.y - 1, p.x + 2, p.y + 2),
            start: (start.x, start.y),
            expected: vec![],
        });
    }
    native_scene_with_tile_edit(native, crops, &[], &[], |_, tile, palette| {
        if let Some(t) = tiles.get(&(tile.x, tile.y)) {
            tile.items.clear();
            for &(appearance, action, unique) in &t.entries {
                let key = format!("oteryn:item.tibia.i{appearance}");
                let index = palette
                    .iter()
                    .position(|s| s == &key)
                    .ok_or("camp palette")?;
                tile.items.push(sector::Item {
                    palette: u32::try_from(index)?,
                    depth: 0,
                    attrs: sector::Attrs {
                        action,
                        unique,
                        ..Default::default()
                    },
                });
            }
        }
        Ok(())
    })
}

async fn play(h: &Harness) -> TestResult {
    prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let wid = deps.admitted.world_id;
    let (controller, activated) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(wid, "content-1")?;
    let generation = controller.active().ok_or("generation")?;
    let native = generation.native_gameplay().ok_or("native")?;
    let callbacks = world_callbacks::load()?;
    let mut route = Vec::new();
    for suffix in [
        "ham-explore",
        "ham-cache",
        "fish-explore",
        "fish-cache",
        "fur-bag-explore",
        "fur-bag-cache",
    ] {
        let key = format!("oteryn:quest-callback/authored-nomads-{suffix}");
        route.push(callbacks.iter().find(|c| c.key == key).ok_or(key)?);
    }
    let world = camps(native, &route)?;
    let origin = local(east(at(route[0])?));
    let cells = world
        .movement_cells(activated.qualified_room().movement_cells())
        .map_err(debug)?;
    let room = super::rust_lottery_fixtures::bundle_action_room(
        activated.qualified_room(),
        &world,
        deps.admitted.world_id,
        &cells,
    )?;
    let bundle_frame = room.frame_binding().digest();
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        bundle_frame,
        room.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        64,
        pin,
    )
    .map_err(debug)?;
    // This generic bundle view has no qualified native onDeath source room.
    runtime.use_classic_creature_deaths().map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, origin)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.combat_room = Some(room);
    // Premium admission follows engworldchg_journals.rs:192-213 for the camp gate.
    let (consumer, clock, activation, _) =
        crate::gameplay_transport::spell_premium_coordinator::purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &activation.activation_id,
            activation.switch_over_us,
            activation.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        crate::gameplay_transport::spell_premium_coordinator::SpellPremiumCoordinator::new(
            consumer,
            Some(clock),
            Some(activation),
            Some(h.root.clone()),
        );
    let mut owner = deps.owner(h, &authority);
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(id(40), deps.admitted.game_session_id);

    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "fence")?
        .ok_or("fence")?;
    admitted.item_fence = Some(fence.item_fence());
    deps.bind_lease(fence.item_fence()).await?;
    admitted.runtime_actor = Some(deps.actor);
    // Admission and carried starter bag as in engworldchg_journals.rs:242-287.
    sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(id(42).as_slice()).bind(id(43).as_slice())
            .bind(generation.identity().server_artifact_digest().as_slice())
            .bind(generation.identity().client_artifact_digest().as_slice())
            .bind(bundle_frame.as_slice()).execute(&h.pool).await?;
    let fresh = super::fresh_fixture::fresh::Source::new(0)?.request()?;
    h.root
        .initialize_admission_equipment(
            &authority,
            &h.node,
            &fence.item_fence(),
            generation.identity().server_artifact_digest(),
            fresh.operation(),
        )
        .await
        .map_err(debug)?;

    h.root
        .grant_starter_items(
            &authority,
            &h.node,
            &fence.item_fence(),
            &crate::gameplay_transport::item_ref_admission::NativeItemWeights(native),
            &crate::durability::starter_grant::StarterTemplate {
                definition: crate::durability::item_mint::TypedDefinitionRef {
                    family: "Item".into(),
                    production_key: "oteryn:item.tibia.i2854".into(),
                    revision_ref: "definition-r1".into(),
                },
                ..crate::durability::starter_grant::StarterTemplate::main()
            },
        )
        .await
        .map_err(debug)?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    let mut inventory = carried(h).await?;
    let mut epoch = 0;
    let mut stage = None;
    let mut done = false;
    for pair in route.as_chunks::<2>().0 {
        let (entry, cache) = (pair[0], pair[1]);
        let gate = entry.world_change.as_deref().ok_or("world gate")?;
        assert_eq!(cache.world_change.as_deref(), Some(gate));
        epoch = (epoch + 1..epoch + 1000)
            .find(|n| {
                changes::roll(wid, *n, 0).is_ok_and(|day| {
                    day.nomads
                        .is_some_and(|camp| Some(camp.key()) == gate.strip_prefix("nomads/"))
                })
            })
            .ok_or("camp day")?;
        super::world_journey_day::publish(h, wid, epoch).await?;
        owner.reset_epoch = epoch;
        assert!(h.root.world_change_active(wid, gate).await?);
        seat(&owner, &admitted, east(at(entry)?)).await?;
        if stage.is_none() {
            // In reach diagonally, but the discovery step has not happened.
            assert_eq!(
                use_marker(&owner, &mut admitted, cache, 1).await?,
                UseDisposition::Rejected
            );
            checkpoint(h, route[5], stage, done, &inventory).await?;
        }
        advance(&mut owner)?;
        let cmd = admitted.continuity.next_command_id;
        step(&owner, &mut admitted, cmd, West).await?;
        position(&owner, &admitted, at(entry)?).await?;
        stage = Some(entry.storage[0].set);
        checkpoint(h, route[5], stage, done, &inventory).await?;
        advance(&mut owner)?;
        let cmd = admitted.continuity.next_command_id;
        assert_eq!(
            use_marker(&owner, &mut admitted, cache, cmd).await?,
            UseDisposition::Committed,
            "{}",
            cache.key
        );
        let reward = cache.item_reward.as_ref().ok_or("cache reward")?;
        *inventory.entry(reward.item.clone()).or_default() += i64::from(reward.count);
        for output in &reward.backpack_outputs {
            *inventory.entry(output.item.clone()).or_default() += i64::from(output.count);
        }
        stage = Some(cache.storage[0].set);
        done = cache.key == route[5].key;
        checkpoint(h, route[5], stage, done, &inventory).await?;
    }
    advance(&mut owner)?;
    let cmd = admitted.continuity.next_command_id;
    assert_eq!(
        use_marker(&owner, &mut admitted, route[5], cmd).await?,
        UseDisposition::Rejected
    );
    checkpoint(h, route[5], stage, true, &inventory).await
}

async fn carried(h: &Harness) -> TestResult<BTreeMap<String, i64>> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT i.definition_production_key,sum(i.quantity)::bigint
 FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
 JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1
 GROUP BY i.definition_production_key",
    )
    .bind(id(41).as_slice())
    .bind(id(42).as_slice())
    .fetch_all(&h.pool)
    .await?;
    Ok(rows.into_iter().collect())
}

async fn checkpoint(
    h: &Harness,
    last: &Callback,
    stage: Option<i64>,
    done: bool,
    inventory: &BTreeMap<String, i64>,
) -> TestResult {
    let actual: Option<i64> =
        sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE track_key=$1")
            .bind(&last.storage[0].track)
            .fetch_optional(&h.pool)
            .await?;
    assert_eq!(actual, stage);
    assert_eq!(&carried(h).await?, inventory);
    completed(h, last, done).await?;
    assert_eq!(earned(h, &last.achievements[0]).await?, i64::from(done));
    Ok(())
}
async fn seat(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    spot: Position,
) -> TestResult {
    o.runtime
        .lock()
        .await
        .place_admitted_respawn(
            p.runtime_actor.ok_or("actor")?,
            p.game_session_id,
            Some(local(spot)),
            |_| true,
        )
        .map_err(debug)?;
    Ok(())
}
async fn position(
    o: &ComposedFreshAdmission<'_, '_, '_>,
    p: &AdmittedSession,
    expected: Position,
) -> TestResult {
    assert_eq!(
        o.runtime
            .lock()
            .await
            .read_actor_position(p.runtime_actor.ok_or("actor")?)
            .map_err(debug)?
            .position(),
        local(expected)
    );
    Ok(())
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
async fn earned(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar(
        "SELECT count(*) FROM game_account_achievements WHERE achievement_key=$1",
    )
    .bind(key)
    .fetch_one(&h.pool)
    .await?)
}
fn advance(o: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    o.clock_origin = o
        .clock_origin
        .checked_sub(std::time::Duration::from_secs(2))
        .ok_or("clock")?;
    Ok(())
}
