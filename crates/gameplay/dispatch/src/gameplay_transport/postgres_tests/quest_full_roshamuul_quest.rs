use super::fixture::{Harness, debug, id};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use super::{
    classic_quest_native_fixtures as native,
    engworldchg_journals_fixtures::value,
    kill_reward_e2e_fixtures::scenario_thread,
    quest_world_callbacks_fixtures::{input_item, local},
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::FirstEntryOutcome;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::world_callbacks::{self, Callback, Position};
use oteryn_gameplay_world_change::counter::CounterKind;
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use std::{num::NonZeroU64, time::Instant};
use world_callbacks::Offering;

#[test]
fn rebuild_traverse_break_wall_and_claim_solace() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "roshamuul_campaign", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    })?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED roshamuul_campaign duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn at(c: &Callback) -> TestResult<Position> {
    Ok(c.selector.native.as_ref().ok_or("native site")?.position)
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
    let find = |name: &str| {
        let suffix = format!("/roshamuul-{name}");
        callbacks
            .iter()
            .find(|c| c.key.ends_with(&suffix))
            .ok_or(suffix)
    };
    let gravel = find("gather-gravel-1")?;
    let mut sites = Vec::new();
    for c in callbacks
        .iter()
        .filter(|c| c.quest == gravel.quest && c.key.contains("/roshamuul-"))
    {
        let pos = at(c)?;
        sites.push((pos.x, pos.y));
    }
    let world = super::qc_pinned_world::world_near(native, &sites)?;
    let origin = local(find("leave-chalk-cave")?.teleport.ok_or("camp landing")?);
    let epoch = 1;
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

    owner.reset_epoch = epoch;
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
    super::world_journey_day::publish(h, wid, epoch).await?;
    let day = h.root.world_changes(wid, epoch).await?.ok_or("day")?;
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
    native
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    owner
        .runtime
        .lock()
        .await
        .install_world_change_cycles(
            epoch,
            day.counter_cycles()
                .map(|(key, generation)| (key.to_owned(), generation))
                .collect(),
        )
        .map_err(debug)?;
    negotiate(
        &owner,
        &mut admitted,
        oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1,
    )?;
    // Two empty buckets and traded Silencer Resonating Chambers are outside supplies.
    let bucket = &gravel.item_on_target.as_ref().ok_or("bucket")?.item;
    for n in 1..=2 {
        input_item(
            &owner,
            fence.item_fence(),
            &Offering {
                position: at(gravel)?,
                item: bucket.clone(),
                count: 1,
            },
            n,
            true,
        )
        .await?;
    }
    let kind = CounterKind::Roshamuul;
    let [bridge, wall] = kind.cooperative_goals().ok_or("Roshamuul goals")?;
    let traverse = find("cross-traverse")?;
    let chalk = find("gather-chalk")?;
    let delivery = find("handover-mortar")?;
    let plateau = find("mark-plateau")?;
    let chamber = find("resonance-chamber")?;
    let crossing = find("cross-wall")?;
    let upper = find("upper-passage")?;
    let reward = upper.item_reward.as_ref().ok_or("Solace")?;
    let material = |c: &Callback| {
        c.item_on_target
            .as_ref()
            .and_then(|i| i.replacement.clone())
            .ok_or("replacement")
    };
    let stone = material(gravel)?;
    let powder = material(chalk)?;
    let mortar = &delivery.item_on_target.as_ref().ok_or("mortar")?.item;
    let mix = "oteryn:item.tibia.i20169";
    let o = &mut owner;
    let p = &mut admitted;
    use UseDisposition::{Committed, Rejected};
    assert_eq!(counter(h, kind).await?.stage, 1);
    act(o, p, traverse, Rejected).await?;
    assert_eq!(value(h, &traverse.storage[0].track).await?, 0);
    let gold = "oteryn:quest-progress/roshamuul/inquisition-gold";
    let box_site = find("mouthpiece")?;
    act(o, p, box_site, Committed).await?;
    act(o, p, box_site, Rejected).await?;
    assert_eq!(quantity(h, "oteryn:item.tibia.i20057").await?, 1);
    let enter = find("enter-chalk-cave")?;
    let leave = find("leave-chalk-cave")?;
    for n in 1..=bridge {
        let site = find(&format!("gather-gravel-{}", (n - 1) % 3 + 1))?;
        act(o, p, site, Committed).await?;
        assert_eq!(value(h, &site.storage[0].track).await?, i64::try_from(n)?);
        act(o, p, enter, Committed).await?;
        assert_eq!(value(h, &enter.storage[0].track).await?, 1);
        act(o, p, chalk, Committed).await?;
        act(o, p, leave, Committed).await?;
        assert_eq!(value(h, &chalk.storage[0].track).await?, i64::try_from(n)?);
        assert_eq!(quantity(h, &stone).await?, 1);
        assert_eq!(quantity(h, &powder).await?, 1);
        craft(o, p, &stone, &powder).await?;
        assert_eq!(quantity(h, &stone).await?, 0);
        assert_eq!(quantity(h, &powder).await?, 0);
        assert_eq!(quantity(h, mix).await?, 1);
        assert_eq!(quantity(h, bucket).await?, 1);
        refill(h, bucket).await?;
        craft(o, p, mix, bucket).await?;
        assert_eq!(quantity(h, mix).await?, 0);
        assert_eq!(quantity(h, mortar).await?, 1);
        assert_eq!(quantity(h, bucket).await?, 1);
        act(o, p, delivery, Committed).await?;
        assert_eq!(quantity(h, mortar).await?, 0);
        assert_eq!(quantity(h, bucket).await?, 2);
        assert_eq!(
            value(h, &delivery.storage[0].track).await?,
            i64::try_from(n)?
        );
        assert_eq!(value(h, gold).await?, i64::try_from(100 * n)?);
        assert_eq!(counter(h, kind).await?.counts[0], n);
    }
    act(o, p, enter, Committed).await?;
    act(o, p, chalk, Committed).await?;
    assert_eq!(
        value(h, &chalk.storage[0].track).await?,
        i64::try_from(bridge)? + 1
    );
    act(o, p, leave, Committed).await?;
    assert_eq!(counter(h, kind).await?.stage, 1);
    save(h, o).await?;
    assert_eq!(counter(h, kind).await?.stage, 2);
    act(o, p, traverse, Committed).await?;
    assert_eq!(value(h, &traverse.storage[0].track).await?, 1);
    for n in 1..=plateau.storage[3].minimum {
        let bone = find(&format!("gather-bone-{n}"))?;
        act(o, p, bone, Committed).await?;
        assert_eq!(value(h, &bone.storage[0].track).await?, 1);
        assert_eq!(value(h, &bone.storage[1].track).await?, n);
        assert_eq!(
            quantity(h, &bone.item_reward.as_ref().ok_or("bone")?.item).await?,
            n
        );
    }
    act(o, p, plateau, Committed).await?;
    assert_eq!(value(h, &plateau.storage[0].track).await?, 1);
    assert_eq!(quantity(h, &powder).await?, 0);
    let horn = &chamber.item_on_target.as_ref().ok_or("chamber")?.item;
    for n in 1..=wall {
        input_item(
            o,
            fence.item_fence(),
            &Offering {
                position: at(chamber)?,
                item: horn.clone(),
                count: 1,
            },
            100 + n,
            true,
        )
        .await?;
        act(o, p, chamber, Committed).await?;
        assert_eq!(quantity(h, horn).await?, 0);
        assert_eq!(
            value(h, &chamber.storage[0].track).await?,
            i64::try_from(n)?
        );
        assert_eq!(value(h, gold).await?, i64::try_from(100 * bridge + 50 * n)?);
        assert_eq!(counter(h, kind).await?.counts[1], n);
    }
    assert_eq!(counter(h, kind).await?.stage, 2);
    save(h, o).await?;
    assert_eq!(counter(h, kind).await?.stage, 3);
    act(o, p, crossing, Committed).await?;
    assert_eq!(value(h, &crossing.storage[0].track).await?, 1);
    completed(h, upper, false).await?;
    assert_eq!(quantity(h, &reward.item).await?, 0);
    for expected in [Committed, Rejected] {
        act(o, p, upper, expected).await?;
        completed(h, upper, true).await?;
        assert_eq!(value(h, &upper.storage[0].track).await?, 1);
        assert_eq!(quantity(h, &reward.item).await?, i64::from(reward.count));
    }
    Ok(())
}

async fn save(h: &Harness, o: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    o.reset_epoch += 1;
    super::world_journey_day::publish(h, o.world_id, o.reset_epoch).await
}

async fn quantity(h: &Harness, key: &str) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT coalesce(sum(i.quantity),0)::bigint FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item WHERE i.lifecycle=1 AND i.definition_production_key=$3").bind(id(41).as_slice()).bind(id(42).as_slice()).bind(key).fetch_one(&h.pool).await?)
}

// Supply water from outside the quest to the only empty bucket after mixing.
async fn refill(h: &Harness, bucket: &str) -> TestResult {
    let mut tx = h.pool.begin().await?;
    sqlx::query("SET LOCAL session_replication_role = replica")
        .execute(&mut *tx)
        .await?;
    let filled=sqlx::query("INSERT INTO game_item_fluid_states(item_instance_id,world_id,fluid_subtype,last_transaction_id)
    SELECT i.item_instance_id,i.world_id,1,game_character_uuid_v7()
    FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c JOIN game_item_instances i ON i.item_instance_id=c.item
    WHERE i.lifecycle=1 AND i.definition_production_key=$3").bind(id(41).as_slice()).bind(id(42).as_slice()).bind(bucket).execute(&mut *tx).await?;
    assert_eq!(filled.rows_affected(), 1);
    tx.commit().await?;
    Ok(())
}

async fn craft(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    source: &str,
    target: &str,
) -> TestResult {
    o.clock_origin -= std::time::Duration::from_millis(500);
    let index = o
        .active_generation
        .and_then(|g| g.native_gameplay())
        .and_then(|n| n.item_index())
        .ok_or("item index")?;
    let reference = |key: &str| {
        index
            .definition_ref("Item", key, "definition-r1")
            .ok_or("craft ingredient")
    };
    let intent = UseIntent {
        target: UseTarget::Item(NonZeroU64::MIN),
        use_with: None,
        use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("target")?)),
        use_with_position: None,
    };
    let payload = encode_item_use_intent(&intent).map_err(debug)?;
    let (next, result, _) = super::item_craft_fixtures::exchange_carried(
        o,
        *p,
        p.continuity.next_command_id,
        &payload,
        Some(reference(source)?),
        Some(reference(target)?),
    )
    .await?;
    assert_eq!(result, UseDisposition::Committed, "{source} on {target}");
    *p = next;
    Ok(())
}

async fn act(
    o: &mut ComposedFreshAdmission<'_, '_, '_>,
    p: &mut AdmittedSession,
    c: &Callback,
    expected: UseDisposition,
) -> TestResult {
    let sel = c.selector.native.as_ref().ok_or("native")?;
    let pos = sel.position;
    let approach = [
        (1, 0),
        (-1, 0),
        (0, 1),
        (0, -1),
        (1, 1),
        (-1, 1),
        (1, -1),
        (-1, -1),
        (0, 0),
    ]
    .into_iter()
    .map(|(x, y)| Position {
        x: pos.x.saturating_add_signed(x),
        y: pos.y.saturating_add_signed(y),
        ..pos
    })
    .find(|&s| native::walkable(o, s))
    .ok_or_else(|| format!("no approach {}", c.key))?;
    seat(o, p, approach).await?;
    // World uses share a one-second action clock.
    o.clock_origin -= std::time::Duration::from_secs(2);
    let result = if let Some(tool) = &c.item_on_target {
        native::use_tool(
            o,
            p,
            tool.item
                .strip_prefix("oteryn:item.tibia.i")
                .ok_or("item")?
                .parse()?,
            pos,
            sel.ordinal,
            0,
        )
        .await
    } else {
        native::use_object(o, p, pos, sel.ordinal).await
    }
    .map_err(|e| format!("{}: {e}", c.key))?;
    assert_eq!(result, expected, "{}", c.key);
    if expected == UseDisposition::Committed
        && let Some(dest) = c.teleport
    {
        position(o, p, dest).await?;
    }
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
fn negotiate(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    capability: u32,
) -> TestResult {
    use crate::gameplay_transport::connection::FreshAdmissionAuthority;
    let mut capabilities = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    capabilities.push(capability);
    if capability == oteryn_protocol_oteryn::world_object::CAPABILITY_ITEM_USE_V1 {
        // support for item views and world use as in coin_exchange.rs:739-748.
        capabilities.extend([4, 6, 11, 18]);
    }
    capabilities.sort_unstable();
    capabilities.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &capabilities,
        )
        .ok_or("capabilities")?;
    assert!(
        admitted
            .continuity
            .selected_capabilities
            .contains(capability)
    );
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
