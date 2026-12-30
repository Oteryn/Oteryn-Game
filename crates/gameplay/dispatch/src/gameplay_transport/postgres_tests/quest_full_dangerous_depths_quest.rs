//! Gnomus on the compiled map. Prepare Premium, level 100 and a starter bag.
//! Shorten travel and place each escort one square from safety. No task
//! counters, tools or rewards are supplied by the fixture.
use super::{
    AdmittedSession, ComposedFreshAdmission, Dependencies, TestResult,
    classic_quest_native_fixtures::walkable,
    classic_quests_fixtures::talk,
    fixture::{Harness, debug, id},
    m39_bone_journey_fixtures::carried,
    prepare_current_session,
    quest_world_callbacks_fixtures::local,
    questpc2_gnomus_fixtures::PREFIX,
    questpc8_authored_programmes_fixtures::{object_target, step, use_target},
    source_map_walk_fixtures::tile,
};
use crate::content::channel_content_pin::ChannelContentPin;
use crate::durability::{item_mint::TypedDefinitionRef, starter_grant::StarterTemplate};
use crate::foundation::ChannelRuntimeV1;
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::item_ref_admission::NativeItemWeights;
use crate::map::overlay::TilePos;
use crate::{durability::quest_state::escort::EscortStep, foundation::MovementLocalPosition};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_gameplay_quests::quest::{
    QuestComparison,
    world_callbacks::{
        Position, embedded_callbacks,
        escort::{EscortRule, rules},
    },
};
use oteryn_gameplay_quests::quest::{loader::load_embedded_quest_state, world_callbacks::Callback};
use oteryn_protocol_oteryn::world_object::{
    UseDisposition, UseIntent, UseTarget, encode_item_use_intent,
};
use oteryn_protocol_oteryn::world_spatial::StepDirection;
use std::{num::NonZeroU64, sync::Arc, time::Instant};

fn daily(suffix: &str) -> TestResult<&'static Callback> {
    let key = format!("oteryn:quest-callback/dangerous-depths-daily/{suffix}");
    embedded_callbacks()?
        .iter()
        .find(|c| c.key == key)
        .ok_or_else(|| key.into())
}
fn site(c: &Callback) -> TestResult<Position> {
    c.selector.position.ok_or_else(|| c.key.clone().into())
}
fn cell(p: Position) -> TilePos {
    tile(p.x, p.y, p.floor)
}

fn start() -> TestResult<Position> {
    Ok(embedded_callbacks()?
        .iter()
        .find(|c| {
            c.key
                .starts_with("oteryn:quest-callback/dangerous-depths/ordnance-")
        })
        .and_then(|c| c.selector.position)
        .ok_or("escort start")?)
}

#[test]
fn gnomus_escorts_measurements_and_charting() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let now = Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(256 << 20, scenario);
    eprintln!(
        "POSTGRES_CASE_COMPLETED dangerous-depths duration={:?} success={}",
        now.elapsed(),
        result.is_ok()
    );
    result
}

async fn scenario(admin: String) -> TestResult {
    let h = Harness::create_with_admission_seed(admin, "depths", false, false).await?;
    eprintln!("POSTGRES_CASE_STARTED dangerous-depths");
    let fresh = prepare_current_session(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut deps = Dependencies::new()?;
    let (controller, content_pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            deps.admitted.world_id,
            "content-1",
        )?;
    let generation = controller.active().ok_or("native generation")?;
    let native = generation.native_gameplay().ok_or("native items")?;
    // The survey sites span several map regions. Keep the production palettes
    // and placements, including both tool dispensers and the escort line.
    let chart = site(daily("charting-tool")?)?;
    let home = Position {
        x: chart.x - 2,
        y: chart.y + 1,
        ..chart
    };
    let north = site(daily("charting-bastion")?)?;
    let south = site(daily("charting-broken-tower")?)?;
    let gate = start()?;
    let world = super::source_world_crop::node_regions(
        tile(home.x - 1, north.y - 1, home.floor),
        tile(gate.x + 1, south.y + 1, home.floor),
        cell(home),
        native,
    )?;
    let cells = world
        .movement_cells(content_pin.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = content_pin.frame_binding().digest();
    let start = local(home);
    let pin = ChannelContentPin::from_activation(
        deps.admitted.world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (start.x, start.y, start.floor),
    );
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        32,
        pin,
    )
    .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_pinned_test_position(deps.actor, start)
        .map_err(debug)?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    deps.admitted.runtime_actor = Some(deps.actor);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    sqlx::query("INSERT INTO game_control_scope_grants VALUES (session_user, encode($1,'hex')::uuid, encode($2,'hex')::uuid, 4)")
        .bind(id(42).as_slice()).bind(id(43).as_slice()).execute(&h.pool).await?;
    sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid, encode($2,'hex')::uuid, 1, NULL, $3, $4, $5)")
        .bind(id(42).as_slice()).bind(id(43).as_slice())
        .bind(generation.identity().server_artifact_digest().as_slice())
        .bind(generation.identity().client_artifact_digest().as_slice()).bind(frame.as_slice())
        .execute(&h.pool).await?;
    let coordinator = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
    let mut owner = deps.owner(&h, &authority);
    owner.premium_coordinator = Some(&coordinator);
    owner.admit_premium(id(40), admitted.game_session_id);
    // Settle the Premium latch before Gnomus checks the session's in-memory view.
    assert!(
        owner
            .session_premium_gate(admitted.game_session_id)
            .await
            .premium_current()
    );
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    owner.quest_catalogue = Some(Arc::new(
        load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone(),
    ));
    let fence = owner
        .current_quest_fence(admitted.game_session_id)
        .await
        .map_err(|()| "quest fence")?
        .ok_or("current quest fence")?;
    deps.bind_lease(fence.item_fence()).await?;
    admitted.item_fence = Some(fence.item_fence());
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
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::capabilities::SelectedCapabilities::select(
            owner.offered_capabilities(),
            &[4, 6, 11, 15, 18],
        )
        .ok_or("USE capabilities")?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_quest_session(&admitted).await;
    owner
        .states
        .chat
        .admit(admitted.game_session_id, "Walker", owner.owner_now());
    super::questpc6_fibula_route_fixtures::level(&owner, &mut admitted, 100).await?;
    let result = Box::pin(play(
        &mut Walk {
            h: &h,
            owner: &mut owner,
            admitted: &mut admitted,
        },
        home,
    ))
    .await;
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await?;
    result
}

struct Walk<'a, 'b, 'c, 'd> {
    h: &'a Harness,
    owner: &'a mut ComposedFreshAdmission<'b, 'c, 'd>,
    admitted: &'a mut AdmittedSession,
}
impl Walk<'_, '_, '_, '_> {
    async fn stand(&self, p: Position) -> TestResult {
        super::explorer_society_journey_fixtures::relocate(self.owner, self.admitted, p).await
    }
    async fn track(&self, key: &str) -> TestResult<i64> {
        super::classic_quests_fixtures::progress(
            self.owner,
            self.admitted,
            self.owner.character,
            key,
        )
        .await
    }
}

async fn play(w: &mut Walk<'_, '_, '_, '_>, home: Position) -> TestResult {
    let [npc] =
        super::classic_quests_fixtures::install(w.owner, w.admitted, ["oteryn:npc.gnomus"]).await?;
    let log = format!("{PREFIX}questline");
    let stage = format!("{PREFIX}gnomes/ordnance");
    talk(w.owner, w.admitted, npc, 34000, "hi").await?;
    super::questpc2_oldrak_fixtures::unoffered_yes(w.owner, w.admitted, npc, 34001).await?;
    assert_eq!(w.track(&log).await?, 0);
    assert_eq!(w.track(&stage).await?, 0);
    let offer = talk(w.owner, w.admitted, npc, 34002, "ordnance").await?;
    assert!(
        offer
            .iter()
            .any(|line| line.contains("reinforcements arrive"))
    );
    talk(w.owner, w.admitted, npc, 34003, "yes").await?;
    assert_eq!(w.track(&log).await?, 1);
    assert_eq!(w.track(&stage).await?, 1);
    let early = talk(w.owner, w.admitted, npc, 34004, "ordnance").await?;
    assert!(early.iter().any(|line| line.contains("finished your job")));
    assert_eq!(w.track(&stage).await?, 1);
    talk(w.owner, w.admitted, npc, 34005, "bye").await?;
    const JAR: u32 = 27654;
    assert_eq!(carried(w.h, JAR).await?, 0);
    let gate = start()?;
    w.stand(Position {
        x: gate.x - 1,
        ..gate
    })
    .await?;
    let command = w.admitted.continuity.next_command_id;
    step(w.owner, w.admitted, command, StepDirection::East).await?;

    assert_eq!(w.track(&stage).await?, 2);
    let rules = rules()?;
    // The same catalogue also contains the Captured Dwarf exit for a different task.
    let ordnance = |creature: &str| {
        rules
            .iter()
            .find(|r| r.stage_track == stage && r.creature == creature)
            .ok_or("Gnomus escort")
    };
    let crawler = ordnance("oteryn:creature.gnome_pack_crawler")?;
    let gnome = ordnance("oteryn:creature.lost_gnome")?;
    let end = *crawler.positions.get(3).ok_or("escort exit")?;
    w.stand(Position {
        x: end.x - 1,
        ..end
    })
    .await?;
    for (rule, expected) in [(crawler, 3), (gnome, 5)] {
        let catalogue = w.owner.quest_catalogue.clone().ok_or("catalogue")?;
        let effect = rule
            .transition(&catalogue)
            .and_then(|t| t.effects.first())
            .ok_or("counter")?;
        let QuestComparison::Lt(cap) = effect.from else {
            return Err("escort cap".into());
        };
        assert_eq!(cap, expected);
        assert_eq!(w.track(&effect.track).await?, 0);
        for n in 1..=cap {
            rescue(w, rule, end).await?;
            assert_eq!(w.track(&effect.track).await?, n);
        }
    }
    let points = format!("{PREFIX}gnomes/points");
    let timer = format!("{PREFIX}gnomes/time_task_ordnance");
    assert_eq!(w.track(&stage).await?, 2);
    assert_eq!(w.track(&points).await?, 0);
    w.stand(home).await?;
    talk(w.owner, w.admitted, npc, 34013, "hi").await?;
    let before: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
        .fetch_one(&w.h.pool)
        .await?;
    let reply = talk(w.owner, w.admitted, npc, 34014, "ordnance").await?;
    assert!(
        reply.iter().any(|line| line.contains("reward and bonus")),
        "{reply:?}"
    );
    let after: i64 = sqlx::query_scalar("SELECT floor(extract(epoch FROM now()))::bigint")
        .fetch_one(&w.h.pool)
        .await?;
    let deadline = w.track(&timer).await?;
    assert!((before..=after).contains(&(deadline - 72000)));
    assert_eq!(w.track(&stage).await?, 3);
    assert_eq!(w.track(&points).await?, 2);
    assert_eq!(carried(w.h, JAR).await?, 2);
    let refused = talk(w.owner, w.admitted, npc, 34015, "ordnance").await?;
    assert!(refused.iter().any(|line| line.contains("Come back later.")));
    assert_eq!(w.track(&timer).await?, deadline);
    assert_eq!(w.track(&points).await?, 2);
    assert_eq!(carried(w.h, JAR).await?, 2);
    for (task, count, expected, total, cmd) in [
        ("measurements", "location_count", 5, 3, 34100),
        ("charting", "charting_count", 6, 5, 34200),
    ] {
        talk(w.owner, w.admitted, npc, cmd, task).await?;
        talk(w.owner, w.admitted, npc, cmd + 1, "yes").await?;
        let stage = format!("{PREFIX}gnomes/{task}");
        assert_eq!(w.track(&stage).await?, 1, "{task}");
        survey(w, task, count, expected).await?;
        w.stand(home).await?;
        talk(w.owner, w.admitted, npc, cmd + 2, "hi").await?;
        let reply = talk(w.owner, w.admitted, npc, cmd + 3, task).await?;
        assert_eq!(w.track(&stage).await?, 2, "{reply:?}");
        assert_eq!(w.track(&points).await?, total);
        assert_eq!(carried(w.h, JAR).await?, total);
    }
    Ok(())
}

async fn survey(
    w: &mut Walk<'_, '_, '_, '_>,
    task: &str,
    count: &str,
    expected: i64,
) -> TestResult {
    let tool = daily(&format!("{task}-tool"))?;
    let p = site(tool)?;
    let at = [
        Position { x: p.x - 1, ..p },
        Position { x: p.x + 1, ..p },
        Position { y: p.y + 1, ..p },
        Position { y: p.y - 1, ..p },
    ]
    .into_iter()
    .find(|p| walkable(w.owner, *p))
    .ok_or("tool approach")?;
    w.stand(at).await?;
    let target = object_target(
        w.owner,
        cell(p),
        u8::try_from(tool.selector.ordinal.ok_or("ordinal")?)?,
    )?;
    let command = w.admitted.continuity.next_command_id;
    assert_eq!(
        use_target(w.owner, w.admitted, command, &target).await?,
        UseDisposition::Committed,
        "{}",
        tool.key
    );
    let counter = format!("{PREFIX}gnomes/{count}");
    assert_eq!(w.track(&counter).await?, 0);
    let prefix = format!("oteryn:quest-callback/dangerous-depths-daily/{task}-");
    let mut observed = 0;
    for row in embedded_callbacks()?
        .iter()
        .filter(|c| c.key.starts_with(&prefix) && c.item_on_target.is_some())
    {
        let [lo, hi] = row.effects.direct_use_area.ok_or("survey area")?;
        let p = (lo.x..=hi.x)
            .flat_map(|x| (lo.y..=hi.y).map(move |y| Position { x, y, ..lo }))
            .find(|p| walkable(w.owner, *p))
            .ok_or("walkable survey site")?;
        w.stand(p).await?;
        let key = &row.item_on_target.as_ref().ok_or("tool")?.item;
        let reference = w
            .owner
            .active_generation
            .and_then(|g| g.native_gameplay())
            .and_then(|n| n.item_index())
            .and_then(|items| items.definition_ref("Item", key, "definition-r1"))
            .ok_or("tool ref")?;
        let payload = encode_item_use_intent(&UseIntent {
            target: UseTarget::Item(NonZeroU64::MIN),
            use_with: None,
            use_with_map_item: None,
            use_with_position: None,
        })
        .map_err(debug)?;
        w.owner.clock_origin = w
            .owner
            .clock_origin
            .checked_sub(std::time::Duration::from_secs(2))
            .ok_or("clock")?;
        let (next, result, _) = super::rust_lottery_fixtures::exchange_latest_source(
            w.owner,
            *w.admitted,
            w.admitted.continuity.next_command_id,
            &payload,
            Some(reference),
        )
        .await?;
        *w.admitted = next;
        assert_eq!(result, UseDisposition::Committed, "{}", row.key);
        observed += 1;
        assert_eq!(w.track(&counter).await?, observed);
    }
    assert_eq!(observed, expected);
    Ok(())
}

async fn rescue(w: &Walk<'_, '_, '_, '_>, rule: &EscortRule, end: Position) -> TestResult {
    let owner = &*w.owner;
    let at = local(end);
    let session = w.admitted.game_session_id;
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(|()| "fence")?
        .ok_or("session")?;
    let (event, monster) = {
        let mut runtime = owner.runtime.lock().await;
        let native = owner
            .active_generation
            .and_then(|a| a.native_gameplay())
            .ok_or("native")?;
        native
            .install_companion_policies(&mut runtime)
            .map_err(debug)?;
        let health = runtime
            .companion_policy(&rule.creature)
            .map_err(debug)?
            .maximum_health;
        let from = MovementLocalPosition { x: at.x + 1, ..at };
        let monster = runtime
            .admit_encounter_actor(&rule.creature, health, from)
            .map_err(debug)?;
        runtime
            .install_creature_policy(monster, &rule.creature)
            .map_err(debug)?;
        let before = runtime.read_actor_position(monster).map_err(debug)?;
        let mut event = EscortStep::prepare(&runtime, monster, before, at, rule.appearance)
            .ok_or("escort preflight")?;
        runtime
            .note_rotten_movement_time(owner.owner_now().get())
            .map_err(debug)?;
        runtime
            .borrow_movement_position()
            .commit_cardinal(before, at)
            .map_err(debug)?;
        let occurrence = runtime
            .committed_movement_occurrence(monster)
            .map_err(debug)?
            .ok_or("movement")?;
        event.bind_movement(occurrence).ok_or("occurrence")?;
        (event, monster)
    };
    let permit = owner.spell_lane_permit().await.map_err(debug)?;
    let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
    let catalogue = owner.quest_catalogue.as_deref().ok_or("catalogue")?;
    let credited = owner
        .root
        .commit_escort_step(
            &permit,
            owner.character,
            owner.holder,
            &event,
            &[fence],
            catalogue,
        )
        .await
        .map_err(debug)?;
    assert_eq!(credited, vec![session]);
    slot.observe_endgame_progression();
    drop(slot);
    owner
        .runtime
        .lock()
        .await
        .remove_encounter_actor(monster)
        .map_err(debug)?;
    drop(permit);
    owner.refresh_quest_session(session, false).await;
    Ok(())
}
