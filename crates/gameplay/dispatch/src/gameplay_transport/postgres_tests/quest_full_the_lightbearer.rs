//! The seasonal USE route. Only travel and the world calendar are accelerated.
use super::fixture::{Harness, debug, id};
use super::quest_world_callbacks_fixtures::{local, world_cells};
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult, prepare_current_session,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::{
    connection::FirstEntryOutcome, npc_command::LUCIUS, quest_callbacks::tile,
};
use crate::map::view::MapFacts;
use oteryn_gameplay_quests::quest::{
    lightbearer::{Action, BASINS, EVENT, QUEST, TRACK, action, callbacks},
    world_callbacks::{Callback, Position},
};
use oteryn_protocol_oteryn::world_object::{
    MapUseTarget, UseDisposition, UseIntent, UseTarget, WorldObjectTarget, encode_item_use_intent,
    encode_use_intent,
};
use std::{
    collections::BTreeMap,
    num::NonZeroU64,
    time::{Duration, Instant},
};

#[test]
fn the_lightbearer_basin_journey() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(
        256 << 20,
        async |admin| {
            let h = Harness::create_with_admission_seed(admin, "lightbearer_journey", false, false)
                .await?;
            super::kill_reward_e2e_fixtures::scenario_thread::with_fixture(h, play).await
        },
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED {QUEST} duration={:?}",
        start.elapsed()
    );
    Ok(())
}

fn find(which: Option<Action>) -> TestResult<&'static Callback> {
    callbacks()?
        .iter()
        .find(|c| action(&c.key) == which)
        .ok_or_else(|| format!("missing {which:?}").into())
}

fn at(c: &Callback) -> TestResult<Position> {
    c.selector
        .position
        .ok_or_else(|| "callback position".into())
}

fn beside(p: Position) -> Position {
    Position { x: p.x + 1, ..p }
}

fn lucius() -> TestResult<Position> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let read = |path: &str| -> TestResult<serde_json::Value> {
        Ok(serde_json::from_slice(&std::fs::read(root.join(path))?)?)
    };
    let index = read("content/world/npc-placements/index.json")?;
    for path in index["shards"].as_array().ok_or("shards")? {
        let data = read(path.as_str().ok_or("path")?)?;
        for record in data["records"].as_array().ok_or("placements")? {
            let d = &record["declaration"];
            if d["npc"] == LUCIUS {
                let mut p: Position = serde_json::from_value(d["cell"].clone())?;
                p.floor = -p.floor;
                return Ok(p);
            }
        }
    }
    Err("Lucius placement".into())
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
    let torch = find(Some(Action::Torch))?;
    let entry = find(Some(Action::Visit))?;
    let npc = lucius()?;
    let mut extra = vec![npc];
    let mut objects = Vec::new();

    for c in callbacks()? {
        let p = at(c)?;
        extra.extend([p, beside(p)]);
        extra.extend(c.teleport);
        let appearance = c.selector.appearance.ok_or("appearance")?;
        if c.selector.native.is_some() && c != torch {
            objects.push((p, appearance));
        }
    }
    let world = world_cells(
        torch,
        at(torch)?,
        torch.selector.appearance.ok_or("torch")?,
        1,
        &objects,
        &[],
        Some((native, &[])),
        &extra,
    )?;
    let origin = local(beside(at(entry)?));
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

    let mut owner = deps.owner(h, &authority);
    owner.reset_epoch = 1;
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
    // Let the reset writer initialize every timer, then move its opening to
    // one minute ago. No player progress or individual refresh is seeded.
    sqlx::query("CREATE FUNCTION seasonal_fixture_clock() RETURNS trigger LANGUAGE plpgsql AS $$
        BEGIN NEW.activated_at=TIMESTAMPTZ '2025-11-11 10:00 Europe/Berlin';
        NEW.reset_month=to_char(game_server_save_day(NEW.activated_at),'YYYY-MM'); RETURN NEW; END $$")
        .execute(&h.pool).await?;
    sqlx::query(
        "CREATE TRIGGER seasonal_fixture_clock BEFORE INSERT ON game_world_reset_epochs
        FOR EACH ROW EXECUTE FUNCTION seasonal_fixture_clock()",
    )
    .execute(&h.pool)
    .await?;
    super::world_journey_day::publish(h, wid, owner.reset_epoch).await?;
    let (opening, refresh, mut deadlines):(i64,i64,Vec<i64>) = sqlx::query_as(
        "WITH shift AS (SELECT floor(extract(epoch FROM clock_timestamp())*1000)::bigint-60000-starts_at_ms AS delta
         FROM game_world_timed_objects WHERE event_key=$1)
         UPDATE game_world_timed_objects SET starts_at_ms=starts_at_ms+delta,
         ends_at_ms=ends_at_ms+delta, rewards_until_ms=rewards_until_ms+delta,
         deadlines_ms=ARRAY(SELECT deadline+delta FROM unnest(deadlines_ms) AS d(deadline))
         FROM shift WHERE event_key=$1 RETURNING starts_at_ms,refresh_ms,deadlines_ms")
        .bind(EVENT).fetch_one(&h.pool).await?;
    assert_eq!(deadlines, vec![opening + refresh; BASINS]);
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
    super::qd_world_fixtures::select_talk_capabilities(
        &owner,
        &mut admitted,
        &[4, 6, 11, 13, 15, 16, 18],
    )?;
    for c in callbacks()?.iter().filter(|c| c.selector.native.is_none()) {
        assert!(
            owner
                .bundle_map()
                .ok_or("map")?
                .facts
                .create_world_change_callback_item(
                    tile(at(c)?),
                    c.selector.appearance.ok_or("appearance")?
                )
        );
    }
    let mut inventory = carried(h).await?;
    let reward = find(Some(Action::Reward { all: false }))?;
    let all = find(Some(Action::Reward { all: true }))?;
    let deed = find(Some(Action::Deed))?;
    use UseDisposition::{Committed, Rejected};
    use_source(&mut owner, &mut admitted, entry, Committed).await?;
    let [actor] =
        super::classic_quests_fixtures::install_positions(&owner, &admitted, [LUCIUS], [npc])
            .await?;
    let lines: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/services-dialogue.json"
    ))?;
    for (id, text, key) in [
        (101, "hi", None),
        (102, "mission", Some("npc_command_torch")),
        (103, "locations", Some("npc_command_locations")),
        (104, "reward", Some("npc_command_reward")),
    ] {
        let reply =
            super::classic_quests_fixtures::talk(&mut owner, &admitted, actor, id, text).await?;
        if let Some(key) = key {
            assert_eq!(reply, [lines[key].as_str().ok_or("line")?]);
        }
    }
    use_source(&mut owner, &mut admitted, reward, Rejected).await?;
    assert_eq!(carried(h).await?, inventory);
    stage(&owner, 0, false).await?;
    use_source(&mut owner, &mut admitted, torch, Committed).await?;
    grant(&mut inventory, torch)?;
    assert_eq!(carried(h).await?, inventory);
    stage(&owner, 1, false).await?;
    use_source(&mut owner, &mut admitted, find(None)?, Committed).await?;
    let awards: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/earned-achievements.json"
    ))?;
    for i in 0..BASINS {
        let basin = find(Some(Action::Basin(i)))?;
        use_source(&mut owner, &mut admitted, basin, Committed).await?;
        let (mask,after):(i64,Vec<i64>)=sqlx::query_as("SELECT contributions, deadlines_ms
            FROM game_world_timed_object_participants JOIN game_world_timed_objects USING(world_id,event_key,starts_at_ms)
            WHERE event_key=$1 AND character_id=encode($2,'hex')::uuid")
            .bind(EVENT).bind(id(41).as_slice()).fetch_one(&h.pool).await?;
        assert_eq!(mask, (1_i64 << (i + 1)) - 1);
        assert!(after[i] > deadlines[i]);
        deadlines[i] = after[i];
        assert_eq!(after, deadlines);
        stage(&owner, 1, false).await?;
        assert_eq!(carried(h).await?, inventory);
        let earned:Vec<String>=sqlx::query_scalar("SELECT achievement_key FROM game_account_achievements WHERE achievement_key IN ($1,$2) ORDER BY achievement_key")
            .bind(awards["basin"].as_str().ok_or("keeper")?).bind(awards["all_basins"].as_str().ok_or("true")?).fetch_all(&h.pool).await?;
        assert_eq!(earned.len(), 1 + usize::from(i + 1 == BASINS));
        assert_eq!(earned[0], awards["basin"]);
    }
    // End the active phase without changing a single earned deadline.
    sqlx::query("UPDATE game_world_timed_objects SET ends_at_ms=floor(extract(epoch FROM clock_timestamp())*1000)::bigint WHERE event_key=$1")
        .bind(EVENT).execute(&h.pool).await?;
    use_source(&mut owner, &mut admitted, entry, Committed).await?;
    for c in [reward, all, deed] {
        use_source(&mut owner, &mut admitted, c, Committed).await?;
        grant(&mut inventory, c)?;
        stage(&owner, 2, true).await?;
        assert_eq!(carried(h).await?, inventory);
        use_source(&mut owner, &mut admitted, c, Rejected).await?;
        assert_eq!(carried(h).await?, inventory);
    }
    let mount = deed.effects.mount_reward.as_ref().ok_or("mount")?;
    let unlocked: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_account_appearance_unlocks WHERE unlock_key=$1",
    )
    .bind(mount.grant_key())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(unlocked, 1);
    Ok(())
}

async fn use_source(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    c: &Callback,
    expected: UseDisposition,
) -> TestResult {
    let p = at(c)?;
    super::questpc8_mystery_geometry_fixtures::arrive(owner, admitted, tile(beside(p))).await?;
    use super::item_craft_fixtures::{ExchangeOperands, SelectedTarget, exchange_with_operands};
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("clock")?;
    if action(&c.key) == Some(Action::Visit) {
        // The ladder helper issues bare USE on the only Added handle at the tile
        // and asserts Committed. The portal is projected by the same map owner.
        assert_eq!(expected, UseDisposition::Committed);
        super::l6_world_puzzles_fixtures::use_added_ladder(owner, admitted, tile(p)).await?;
    } else {
        let mut operands = ExchangeOperands::default();
        let payload = if let Some(tool) = &c.item_on_target {
            let reference = owner
                .active_generation
                .and_then(|g| g.native_gameplay())
                .and_then(|n| n.item_index())
                .and_then(|i| i.definition_ref("Item", &tool.item, "definition-r1"))
                .ok_or("torch definition")?;
            operands.current_source = Some(reference);
            let pos = local(p);
            operands.selected_target = Some(SelectedTarget::OnMap(
                pos.x,
                pos.y,
                pos.floor,
                c.selector.appearance.ok_or("basin")?,
            ));
            // Both handles are replaced from the live inventory and map snapshot.
            encode_item_use_intent(&UseIntent {
                target: UseTarget::Item(NonZeroU64::MIN),
                use_with_map_item: Some(MapUseTarget::Item(NonZeroU64::new(2).ok_or("target")?)),
                use_with: None,
                use_with_position: None,
            })
            .map_err(debug)?
        } else {
            let map = owner.bundle_map().ok_or("map")?;
            let native = c.selector.native.as_ref().ok_or("native")?;
            let key = oteryn_world_bundle::bundle::placement_key(p.floor, p.x, p.y, native.ordinal)
                .ok_or("placement")?;
            let mut placement = map.overlay.base().digest().to_vec();
            placement.extend_from_slice(&key.to_be_bytes());
            encode_use_intent(&WorldObjectTarget {
                placement,
                expected_revision: map.facts.object_revision(key),
            })
            .map_err(debug)?
        };
        let (next, outcome, _) = exchange_with_operands(
            owner,
            *admitted,
            admitted.continuity.next_command_id,
            &payload,
            operands,
        )
        .await
        .map_err(|e| format!("{}: {e}", c.key))?;
        *admitted = next;
        assert_eq!(outcome, expected, "{}", c.key);
    }
    if let Some(destination) = c.teleport {
        assert_eq!(
            super::full_world_support::position(owner, admitted.runtime_actor.ok_or("actor")?)
                .await?,
            local(destination)
        );
    }
    Ok(())
}

async fn stage(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    value: i64,
    completed: bool,
) -> TestResult {
    let character = crate::domain::CharacterId::from_bytes(id(41)).map_err(debug)?;
    let state = owner
        .root
        .read_character_quest_state(owner.character, character)
        .await
        .map_err(debug)?;
    assert_eq!(
        state.tracks().get(TRACK).copied().unwrap_or_default(),
        value
    );
    assert_eq!(
        state.states().get(QUEST).is_some_and(|s| s.completed),
        completed
    );
    Ok(())
}

type Inventory = BTreeMap<String, i64>;
async fn carried(h: &Harness) -> TestResult<Inventory> {
    let rows:Vec<(String,i64)>=sqlx::query_as("SELECT i.definition_production_key,sum(i.quantity)::bigint
        FROM game_quest_callback_carried(encode($1,'hex')::uuid,encode($2,'hex')::uuid) c
        JOIN game_item_instances i ON i.item_instance_id=c.item AND i.lifecycle=1 GROUP BY i.definition_production_key")
        .bind(id(41).as_slice()).bind(id(42).as_slice()).fetch_all(&h.pool).await?;
    Ok(rows.into_iter().collect())
}
fn grant(items: &mut Inventory, c: &Callback) -> TestResult {
    let reward = c.effects.item_reward.as_ref().ok_or("item reward")?;
    *items.entry(reward.item.clone()).or_default() += i64::from(reward.count);
    for child in reward.contents.iter().chain(&reward.additional) {
        *items.entry(child.item.clone()).or_default() += i64::from(child.count);
    }
    Ok(())
}
