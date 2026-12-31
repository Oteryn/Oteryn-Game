//! Slice through Malice and the Mirrored Nightmare landing.
//! Use the same pinned room and combat flow as w11_world_journeys.
use super::fixture::{Harness, debug};
use super::m01b_explore_fixtures::koshei::relocate;
use super::soul_war_fixtures::current;
use super::{ComposedFreshAdmission, Dependencies, TestResult, reset};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, captured_boss_levers,
};
use crate::foundation::{
    ChannelContentPin, CommandId, CommandRef, ExactActorRef, GameSessionId, OwnerDamageCommand,
    RuntimeScopeRefV1,
};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::boss_encounter as wire;
use std::time::Duration;

use crate::durability::quest_state::soul_war::SoulWarCommand;
use oteryn_gameplay_quests::quest::soul_war::SoulWarRefusal;
use oteryn_gameplay_quests::quest::{reward_callbacks, soul_war::SoulWarBoss};
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};

#[test]
fn revenant_outfits_to_mirrored_nightmare() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = std::time::Instant::now();
    let result =
        super::kill_reward_e2e_fixtures::scenario_thread::run_async_with_stack(256 << 20, journey);
    eprintln!(
        "POSTGRES_CASE_COMPLETED revenant_outfits duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

fn lever(key: &str) -> TestResult<Position> {
    let candidates = captured_boss_levers().map_err(debug)?;
    let &[x, y, z] = candidates
        .iter()
        .find(|row| row.creature_key.as_deref() == Some(key))
        .and_then(|row| row.lever_positions.first())
        .ok_or_else(|| format!("first captured pad: {key}"))?;
    Ok(Position {
        x: u16::try_from(x)?,
        y: u16::try_from(y)?,
        floor: -i8::try_from(z)?,
    })
}

async fn journey(admin: String) -> TestResult {
    reset();
    let callbacks = reward_callbacks::load()?;
    let mut stages = callbacks
        .iter()
        .filter(|c| c.quest == "oteryn:quest.revenant_outfits_quest");
    let skull = stages.next().ok_or("skull callback")?;
    let bracelet = stages.next().ok_or("bracelet callback")?;
    assert!(stages.next().is_none());
    assert_eq!(skull.reply, ["Now the beast is unleashed!"]);
    assert_eq!(bracelet.reply, ["Wild power flows though your body!"]);
    let key = "oteryn:creature.goshnar_s_malice";
    let chain = &[
        (Room::GoshnarsMalice, key),
        (
            Room::GoshnarsMegalomania,
            "oteryn:creature.goshnar_s_megalomania_purple",
        ),
    ];
    let &(_, final_key) = chain.last().ok_or("endgame final")?;
    // place_npc installs the speaker one square east of the player.
    let placements: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/world/npc-placements/placements-00000-00055.json"
    ))?;
    let cell = &placements["records"]
        .as_array()
        .ok_or("placements")?
        .iter()
        .map(|r| &r["declaration"])
        .find(|r| r["npc"] == skull.npc)
        .ok_or("Flickering Soul")?["cell"];
    let start = Position {
        x: serde_json::from_value::<u16>(cell["x"].clone())? - 1,
        y: serde_json::from_value(cell["y"].clone())?,
        floor: -serde_json::from_value::<i8>(cell["floor"].clone())?,
    };
    let entrances: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/movement/soul-war-entrances.json"
    ))?;
    let hunts: [[[i32; 3]; 2]; 5] = serde_json::from_value(entrances["hunts"].clone())?;

    // The fog portal has no native Item profile. Use the same Crystal
    // collision fallback as the server when booting the pinned World.
    let world_id = super::fixture::fence(1)?.runtime_scope.world_id();
    let (controller, baseline) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    let active = controller.active().ok_or("active World generation")?;
    let world = super::qc_pinned_world::world(active.native_gameplay().ok_or("native gameplay")?)?;
    let origin = super::quest_world_callbacks_fixtures::local(start);
    let frame = world.frame_binding_digest(world_id);
    let cells = world
        .movement_cells(baseline.qualified_room().movement_cells())
        .map_err(debug)?;
    let world_room = baseline
        .qualified_room()
        .bundle_view(
            cells,
            frame,
            world.map_revision_digest(),
            crate::content::NativeEntryStart {
                x: origin.x,
                y: origin.y,
                floor: origin.floor,
            },
        )
        .ok_or("published World room")?;
    let pin = ChannelContentPin::from_activation(
        world_id,
        active.activation_sequence(),
        active.identity().server_artifact_digest(),
        active.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let entry_pin = baseline.into_channel_pin();
    let deps = Dependencies::with_content_and_capacity(
        pin.clone(),
        world_room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    let mut rooms = Vec::new();
    for &(kind, _) in chain {
        let raw = active
            .qualify_activity_source_room(&world_room, kind)
            .map_err(debug)?;
        let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
            &raw,
            kind,
            active,
            pin.world_id(),
            deps.admitted.channel_id,
        )
        .map_err(|_| format!("pinned destination {kind:?}"))?;
        rooms.push((kind, room));
    }

    let h = Harness::create_quest_reward(admin, "revenant_journey", true).await?;
    let evidence = super::house_transfer_fixtures::RecoverySource::start(&h).await?;
    super::house_transfer_fixtures::prepare_owned_session(&h).await?;

    super::item_look_fixtures::seed_main_backpack(&h, &[]).await?;
    let premium = super::qengine_endgame_stories_fixtures::current_premium(&h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let mut owner = deps.owner(&h, &authority);
    owner.evidence = &evidence.evidence;
    owner.active_generation = Some(active);
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&world_room), Some(&world_room));
    let catalogue = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(catalogue.catalogue().clone()));
    for (kind, room) in &rooms {
        owner
            .activity_runtimes
            .register_source_room(*kind, room)
            .map_err(|_| "register pinned destination")?;
    }
    super::boss_activity_fixtures::issue_content_and_reset_with_runtime_pin(
        &h,
        &entry_pin,
        &pin,
        world.map_revision(),
    )
    .await?;
    let mut admitted = deps.admitted;
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(
            &owner,
            &[
                4,
                6,
                7,
                10,
                11,
                12,
                15,
                17,
                18,
                23,
                30,
                92,
                wire::CAPABILITY_BOSS_ENCOUNTER_V1,
                385,
            ],
        )
        .await
        .ok_or("native endgame capabilities")?;
    super::srx3_activity_source_fixture::prepare_player(&h, &owner, &mut admitted, 1999).await?;

    let session = admitted.game_session_id;
    owner.premium_coordinator = Some(&premium);
    owner.admit_premium(super::fixture::id(40), session);
    owner.admit_quest_session(&admitted).await;
    let player = admitted.runtime_actor.ok_or("player")?;
    let npc =
        super::rotten_blood_progression_fixtures::place_npc(&owner, player, session, &skull.npc)
            .await?;
    let initial = current(&owner, session).await?;
    assert!(
        !h.root
            .read_soul_war_state(&authority, &h.node, initial)
            .await?
            .access()
    );
    for (number, text) in [(40, "hi"), (41, "task"), (42, "yes")] {
        advance_npc_or_use(&mut owner)?;
        super::rotten_blood_progression_fixtures::talk(&owner, player, session, npc, number, text)
            .await?;
        let fence = current(&owner, session).await?;
        let state = h
            .root
            .read_soul_war_state(&authority, &h.node, fence)
            .await?;
        assert_eq!(state.access(), text == "yes");
        assert_eq!(state.defeated_bosses, 0);
        admitted.item_fence = Some(fence.item_fence());
    }
    owner
        .activity_runtimes
        .remember(admitted)
        .map_err(|_| "world session")?;
    let origin = admitted.item_fence.ok_or("origin fence")?.runtime_scope;

    // One assignment per fight. The unused final assignment crosses the
    // counterfactual refusal, so missing capacity cannot mask a quest refusal.
    for index in 0..chain.len() {
        super::activity_runtime_fixtures::allocate_ready_instance(&h, 218 + u8::try_from(index)?)
            .await?;
    }
    relocate(&owner, player, session, lever(final_key)?).await?;
    super::first_step_statics::load_first_step_statics(&owner)?;
    let (_, refused, barrier) =
        super::boss_activity_fixtures::exchange(&owner, &mut admitted, final_key, false).await?;
    assert_eq!(
        refused,
        wire::BossActivityReply::Refused(wire::BossActivityRefusal::AuthorityRejected)
    );
    assert!(barrier.is_none());

    fog_portal(&mut owner, &admitted, hunts[0]).await?;
    relocate(&owner, player, session, lever(key)?).await?;
    let (_, reply, barrier) =
        super::boss_activity_fixtures::exchange(&owner, &mut admitted, key, true)
            .await
            .map_err(|error| format!("{key}: lever entry: {error}"))?;
    assert!(matches!(reply, wire::BossActivityReply::Accepted { .. }));
    assert!(barrier.is_some(), "{key}: in-instance snapshot");
    let fence = admitted.item_fence.ok_or("current Instance fence")?;
    let RuntimeScopeRefV1::Instance { instance_id, .. } = fence.runtime_scope else {
        return Err("lever must transfer into its pinned Instance".into());
    };
    let instance = owner
        .activity_runtimes
        .get(fence.runtime_scope, fence.scope_ownership_generation.get())
        .ok_or("current Instance owner")?;
    let view = owner.runtime_view(&instance);
    view.refresh_quest_session(admitted.game_session_id, false)
        .await;
    let player = admitted.runtime_actor.ok_or("current Instance player")?;
    assert!(
        view.refresh_source_party_presence(player, admitted.game_session_id)
            .await
    );
    defeat(&view, &admitted, key, 32101).await?;
    keep_player_alive(&view, &admitted, key).await?;

    let exit_deadline: i64 = sqlx::query_scalar(
        "SELECT exit_deadline FROM game_boss_room_activities
             WHERE instance_id=encode($1,'hex')::uuid AND state=2",
    )
    .bind(instance_id.as_slice())
    .fetch_one(&h.pool)
    .await?;
    // Only the return samples the virtual clock. The fight uses real database time.
    let return_clock = h
        .root
        .scoped_test_quest_clock((exit_deadline + 999) / 1000)?;
    let (_, reply, barrier) = super::boss_activity_fixtures::exchange_command(
        &owner,
        &mut admitted,
        key,
        true,
        wire::COMMAND_TYPE_BOSS_DEFEATED,
    )
    .await
    .map_err(|error| format!("{key}: defeated return: {error}"))?;
    drop(return_clock);
    assert!(matches!(reply, wire::BossActivityReply::Accepted { .. }));
    assert!(barrier.is_some(), "{key}: return snapshot");
    assert_eq!(
        admitted
            .item_fence
            .ok_or("returned World fence")?
            .runtime_scope,
        origin
    );

    let state = h
        .root
        .read_soul_war_state(
            &authority,
            &h.node,
            current(&owner, admitted.game_session_id).await?,
        )
        .await?;
    assert!(state.access());
    assert!(!state.completed() && !state.chain_ready() && !state.reward_claimed());
    assert_eq!(state.defeated_bosses, SoulWarBoss::Malice.bit());
    assert!(state.first_taint_at.is_some());

    // Fandom, Soul War Quest/Spoiler: the rightmost portal leads to Greed.
    fog_portal(&mut owner, &admitted, hunts[4]).await?;
    let session = admitted.game_session_id;
    let fence = current(&owner, session).await?;
    assert_eq!(
        h.root
            .read_soul_war_state(&authority, &h.node, fence)
            .await?,
        state
    );
    for replayed in [false, true] {
        let report = super::soul_war_fixtures::command(
            &owner,
            session,
            505,
            SoulWarCommand::ReportCompletion,
        )
        .await?;
        assert_eq!(report.result, Err(SoulWarRefusal::CompletionRequired));
        assert_eq!(report.replayed, replayed);
        assert_eq!(report.character_revision, fence.expected_character_revision);
    }
    let grants: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/cosmetics/quest-grants.json"
    ))?;
    let rewards: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM game_account_appearance_unlocks
                 WHERE unlock_key=$1 OR unlock_key LIKE 'oteryn:outfit.revenant/quest-grant/%'),
                (SELECT count(*) FROM game_account_achievements
                 WHERE achievement_key='oteryn:achievement/unleash_the_beast')",
    )
    .bind(grants["revenant"].as_str().ok_or("base")?)
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(rewards, (0, 0));
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
}
async fn fog_portal(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    [[x, y, z], destination]: [[i32; 3]; 2],
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("World player")?;
    let session = admitted.game_session_id;
    let origin = Position {
        x: u16::try_from(x)?,
        y: u16::try_from(y - 1)?,
        floor: -i8::try_from(z)?,
    };
    relocate(owner, player, session, origin).await?;
    let before = owner
        .runtime
        .lock()
        .await
        .read_actor_position(player)
        .map_err(debug)?;
    assert_eq!(
        before.position(),
        super::quest_world_callbacks_fixtures::local(origin)
    );
    advance_npc_or_use(owner)?;
    let (step, _) = owner
        .ordinary_paced_step(player, session, StepDirection::South, Some(before), None)
        .await;
    assert_eq!(
        step.disposition,
        StepDisposition::Moved,
        "fog portal at {x},{y},{z}"
    );
    assert!(owner.settle_step_publications(player, session).await);
    let at = owner
        .runtime
        .lock()
        .await
        .read_actor_position(player)
        .map_err(debug)?
        .position();
    assert_eq!([at.x, at.y, i32::from(at.floor)], destination);
    Ok(())
}

fn advance_npc_or_use(owner: &mut ComposedFreshAdmission<'_, '_, '_>) -> TestResult {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("action pace")?;
    Ok(())
}

/// The room's native creatures fight back while this journey waits for them.
/// A dead player has no Defeated return, so heal through the health owner.
async fn keep_player_alive(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("current fight player")?;
    let session = admitted.game_session_id;
    let runtime = view.runtime.lock().await;
    let mut states = view.states.spell_states.lock().await;
    let state = states
        .get(&runtime, player, session)
        .ok_or("current fight player vitals")?;
    assert!(
        state.vitals().health > 0,
        "{key}: the player died in the room"
    );
    let maximum = state.character_facts().max_health;
    states
        .apply_health_gain(&runtime, player, session, u64::from(maximum))
        .ok_or("current fight player health credit")?;
    Ok(())
}

async fn await_creature(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
) -> TestResult<ExactActorRef> {
    tokio::time::timeout(Duration::from_secs(16), async {
        loop {
            keep_player_alive(owner, admitted, key).await?;
            super::srx3_native_source_cast_fixtures::settle_monster_melee_at(
                owner,
                owner.owner_now().get(),
            )
            .await?;
            let runtime = owner.runtime.lock().await;
            if let Some(actor) = runtime
                .current_live_creature_census()
                .map_err(debug)?
                .into_iter()
                .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
            {
                return Ok(actor);
            }
            drop(runtime);
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    })
    .await
    .map_err(|_| format!("native actor did not appear: {key}"))?
}

async fn defeat(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    key: &str,
    combat_id: u64,
) -> TestResult {
    let boss = await_creature(view, admitted, key).await?;
    keep_player_alive(view, admitted, key).await?;
    super::srx3_activity_source_fixture::drive_native_cycle(view).await?;
    let native = view
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native combat content")?;
    let session = admitted.game_session_id;
    let player = admitted.runtime_actor.ok_or("current fight player")?;
    let now = view.owner_now();
    {
        let mut runtime = view.runtime.lock().await;
        let states = view.states.spell_states.try_lock().map_err(debug)?;
        let attack = view.states.attack.try_lock().map_err(debug)?;
        let lease = runtime
            .bound_attacker_lease(player, session)
            .map_err(debug)?;
        let snapshot = runtime.companion_snapshot(boss).map_err(debug)?;
        let damage = snapshot.health;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(now.get())
            .commit_damage_for_bound_attacker(
                boss,
                player,
                CommandRef::new(session, CommandId::new(combat_id).map_err(debug)?),
                0,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: key.as_bytes(),
                    binding: b"w11-world-fight",
                    damage,
                },
            )
            .map_err(debug)?;
        assert!(hit.applied && hit.health_before > 0 && hit.health_after == 0);
        let activity = attack.shared_experience_cells();
        record_creature_kill(
            &mut runtime,
            KillSink {
                prey: Some(&states),
                activity: &activity,
                queue: attack.kills(),
                rewards: native.reward_table(),
                charms: Some(view.imported_charms),
            },
            boss,
            crate::combat::CapturedRewardPrincipal {
                character: lease.character_id(),
                lease_generation: lease.generation(),
                session,
                actor: player,
            },
            now.get() / 1000,
            Some(now),
        );
        assert!(
            attack.kills().has_session(session),
            "{key}: actual lethal reward entry"
        );
    }
    if let Some(head) = view
        .runtime
        .lock()
        .await
        .next_source_creature_death()
        .map_err(debug)?
    {
        assert_eq!(
            head.actor(),
            boss,
            "only this boss should have a queued death"
        );
    }
    settle_credited_death(view, session, boss, key).await
}

async fn settle_credited_death(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    session: GameSessionId,
    actor: ExactActorRef,
    key: &str,
) -> TestResult {
    // The production reward drain owns the credited death, including the
    // copied callbacks it must finish before taking the queued reward.
    let drained = await_reward_drain(
        key,
        super::srx3_native_source_cast_fixtures::NATIVE_TURN_TIMEOUT,
        async || {
            view.root.await_ready().await?;
            Ok(view.drain_kill_rewards(session).await)
        },
    )
    .await?;
    assert_eq!(drained, DrainOutcome::Drained, "{key}");
    {
        let runtime = view.runtime.lock().await;
        assert!(!runtime.has_pending_source_creature_deaths(), "{key}");
        assert!(
            !runtime.corpse_projection_pinned(actor),
            "{key}: the reward drain must acknowledge the exact corpse"
        );
    }
    assert!(
        view.states
            .spell_states
            .lock()
            .await
            .source_death_corpse
            .is_none(),
        "{key}: no uncredited corpse may remain"
    );
    Ok(())
}

async fn await_reward_drain(
    key: &str,
    timeout: Duration,
    mut drain: impl AsyncFnMut() -> Result<DrainOutcome, crate::durability::DurabilityError>,
) -> TestResult<DrainOutcome> {
    let mut last_outcome = None;
    let drained = tokio::time::timeout(timeout, async {
        loop {
            let outcome = drain().await?;
            last_outcome = Some(outcome);
            if outcome == DrainOutcome::Drained {
                return Ok::<_, crate::durability::DurabilityError>(outcome);
            }
            // Match the activity owner's cadence between lifecycle passes.
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .map_err(|_| {
        let last = last_outcome.map_or_else(|| "none".into(), |outcome| format!("{outcome:?}"));
        format!("{key}: credited source death and reward settlement (last DrainOutcome: {last})")
    })??;
    Ok(drained)
}
