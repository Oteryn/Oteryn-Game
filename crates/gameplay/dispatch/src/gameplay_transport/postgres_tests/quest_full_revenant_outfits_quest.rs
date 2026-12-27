//! One character from Flickering Soul's offer through both carried USE commands.
//! Uses the pinned room and combat flow of w11_world_journeys (private to that case).
use super::fixture::{Harness, debug};
use super::m01b_explore_fixtures::koshei::relocate;
use super::soul_war_fixtures::current;
use super::srx3_native_source_cast_fixtures::{
    NATIVE_TURN_TIMEOUT, NativeOwnerClock, next_native_melee_deadline,
    settle_monster_melee_at_until,
};
use super::{ComposedFreshAdmission, Dependencies, TestResult, reset};
use crate::content::bosses::activity_template::{
    PinnedActivitySourceRoom as Room, captured_boss_levers,
};
use crate::foundation::{
    CommandId, CommandRef, ExactActorRef, GameSessionId, MovementLocalPosition, OwnerDamageCommand,
    RuntimeScopeRefV1,
};
use crate::gameplay_transport::connection::AdmittedSession;
use crate::gameplay_transport::kill_reward::{DrainOutcome, KillSink, record_creature_kill};
use oteryn_gameplay_encounters::bosses::goshnars_greed as greed;
use oteryn_gameplay_quests::quest::world_callbacks::Position;
use oteryn_protocol_oteryn::boss_encounter as wire;
use std::time::Duration;

const MALICE: (Room, &str) = (Room::GoshnarsMalice, "oteryn:creature.goshnar_s_malice");
const SOUL_WAR: &[(Room, &str)] = &[
    MALICE,
    (Room::GoshnarsGreed, "oteryn:creature.goshnar_s_greed"),
    (Room::GoshnarsSpite, "oteryn:creature.goshnar_s_spite"),
    (Room::GoshnarsCruelty, "oteryn:creature.goshnar_s_cruelty"),
    (Room::GoshnarsHatred, "oteryn:creature.goshnar_s_hatred"),
    (
        Room::GoshnarsMegalomania,
        "oteryn:creature.goshnar_s_megalomania_purple",
    ),
];
const ASPECT: &str = "oteryn:creature.aspect_of_power";
const GREEN: &str = "oteryn:creature.goshnar_s_megalomania_green";

use super::qengine_voucher_stories_fixtures::{mask, mint, quantity, use_native};
use oteryn_gameplay_quests::quest::{reward_callbacks, soul_war::SoulWarBoss};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn revenant_outfits_full_journey() -> TestResult {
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
    let chain = SOUL_WAR;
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

    let (scene, world, entry_pin) =
        super::srx3_soul_war_world_fixture_fixtures::source_world_with_bundle(
            MovementLocalPosition {
                x: i32::from(start.x),
                y: i32::from(start.y),
                floor: -i16::from(start.floor),
            },
        )?;
    let active = scene.controller.active().ok_or("active World generation")?;
    let deps = Dependencies::with_content_and_capacity(
        scene.pin.clone(),
        scene.room.clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        16,
    )?;
    let mut rooms = Vec::new();
    for &(kind, _) in chain {
        let raw = active
            .qualify_activity_source_room(&scene.room, kind)
            .map_err(debug)?;
        let room = crate::gameplay_transport::activity_runtime::source_bundle::qualify(
            &raw,
            kind,
            active,
            scene.pin.world_id(),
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
    owner.rooms = crate::gameplay_transport::SeamRooms::new(Some(&scene.room), Some(&scene.room));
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
        &scene.pin,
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

    let mut flags = 0;
    let mut first_taint = None;
    // Each Soul War target gets a new combat command, including across rooms.
    let mut next_combat_id = 32101;
    for (index, &(kind, key)) in chain.iter().enumerate() {
        let session = admitted.game_session_id;
        let player = admitted.runtime_actor.ok_or("current World player")?;
        // Left-to-right portal indices from Soul War Quest/Spoiler.
        if let Some(&portal) = [0, 4, 2, 3, 1].get(index) {
            let [[x, y, z], destination] = hunts[portal];
            relocate(
                &owner,
                player,
                session,
                Position {
                    x: u16::try_from(x)?,
                    y: u16::try_from(y - 1)?,
                    floor: -i8::try_from(z)?,
                },
            )
            .await?;
            advance_npc_or_use(&mut owner)?;
            let (step, _) = owner
                .ordinary_paced_step(
                    player,
                    session,
                    oteryn_protocol_oteryn::world_spatial::StepDirection::South,
                    None,
                    None,
                )
                .await;
            assert_eq!(
                step.disposition,
                oteryn_protocol_oteryn::world_spatial::StepDisposition::Moved,
                "{key} fog portal"
            );
            assert!(owner.settle_step_publications(player, session).await);
            let at = owner
                .runtime
                .lock()
                .await
                .read_actor_position(player)
                .map_err(debug)?
                .position();
            assert_eq!(
                [at.x, at.y, i32::from(at.floor)],
                destination,
                "{key} landing"
            );
        }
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
        let greed_clock = (kind == Room::GoshnarsGreed).then(|| NativeOwnerClock::new(&view));
        if let Some(clock) = &greed_clock {
            open_greed(&view, &admitted, clock, &mut next_combat_id).await?;
        }
        let lethal_key = if kind == Room::GoshnarsMegalomania {
            step_off_megalomania_beam_axes(&view, &admitted).await?;
            open_megalomania(&view, &admitted, &mut next_combat_id).await?;
            GREEN
        } else {
            key
        };
        defeat(&view, &admitted, lethal_key, next_combat_id).await?;
        keep_player_alive(&view, &admitted, key).await?;
        next_combat_id += 1;
        let exit_deadline: i64 = sqlx::query_scalar(
            "SELECT exit_deadline FROM game_boss_room_activities
             WHERE instance_id=encode($1,'hex')::uuid AND state=2",
        )
        .bind(instance_id.as_slice())
        .fetch_one(&h.pool)
        .await?;
        // Only the return samples the virtual clock. The next fight still
        // admits and captures its native death in real database time.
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
        let final_boss = index + 1 == chain.len();
        assert_eq!(state.completed(), final_boss);
        if final_boss {
            assert_eq!(state.defeated_bosses, 0);
            assert_eq!(state.first_taint_at, None);
        } else {
            flags |= SoulWarBoss::from_creature(key).ok_or("taint boss")?.bit();
            assert_eq!(state.defeated_bosses, flags);
            assert_eq!(state.chain_ready(), index + 2 == chain.len());
            let at = state.first_taint_at.ok_or("first taint clock")?;
            assert_eq!(at, *first_taint.get_or_insert(at));
        }
    }
    // Each scope handoff retires the previous chat and NPC conversation.
    let session = admitted.game_session_id;
    owner
        .states
        .chat
        .admit(session, "Revenant Hero", owner.owner_now());
    owner.states.chat.set_npc_service(session);
    owner.admit_quest_session(&admitted).await;
    let player = admitted.runtime_actor.ok_or("returned player")?;
    relocate(&owner, player, session, start).await?;
    let grants: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/cosmetics/quest-grants.json"
    ))?;
    let base = grants["revenant"].as_str().ok_or("base")?;
    for (number, text) in [(80, "hi"), (81, "task"), (82, "task")] {
        advance_npc_or_use(&mut owner)?;
        super::rotten_blood_progression_fixtures::talk(&owner, player, session, npc, number, text)
            .await?;
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_appearance_unlock_receipts
             WHERE unlock_key=$1 AND source_kind='quest'",
        )
        .bind(base)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, i64::from(text == "task"));
    }
    // Use the World outfit fixture's capability set after the boss transfers.
    let mut selected = admitted
        .continuity
        .selected_capabilities
        .as_slice()
        .to_vec();
    selected.extend([
        3,
        oteryn_protocol_oteryn::appearance::CAPABILITY_APPEARANCE_V1,
    ]);
    selected.sort_unstable();
    selected.dedup();
    admitted.continuity.selected_capabilities =
        crate::gameplay_transport::connection::fresh_capability_selection(&owner, &selected)
            .await
            .ok_or("World outfit capabilities")?;
    owner.admit_premium(super::fixture::id(40), session);
    admitted.item_fence = Some(current(&owner, session).await?.item_fence());
    owner.admit_quest_session(&admitted).await;
    let outfit = &skull.outfit.as_ref().ok_or("Revenant")?.outfit;
    assert_eq!(outfit, "oteryn:outfit.revenant");
    mask(&owner, &admitted, outfit, 0).await?;
    // Market purchases, including a spare skull for a fresh replay attempt.
    let mut ordinal = 99000;
    for item in [34075, 34075, 34076] {
        mint(&owner, &admitted, item, 1, &mut ordinal).await?;
    }
    for (item, result, bits, skulls, bracelets) in [
        (34076, UseDisposition::Rejected, 0, 2, 1),
        (34075, UseDisposition::Committed, 2, 1, 1),
        (34076, UseDisposition::Committed, 3, 1, 0),
        (34075, UseDisposition::Rejected, 3, 1, 0),
    ] {
        advance_npc_or_use(&mut owner)?;
        use_native(&owner, &mut admitted, item, result).await?;
        mask(&owner, &admitted, outfit, bits).await?;
        assert_eq!(quantity(&h, 34075).await?, skulls);
        assert_eq!(quantity(&h, 34076).await?, bracelets);
        let count: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM game_account_achievements
             WHERE achievement_key='oteryn:achievement/unleash_the_beast'",
        )
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(count, i64::from(bits == 3));
    }
    drop(owner);
    drop(authority);
    drop(seal);
    h.cleanup().await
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

async fn open_greed(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    clock: &NativeOwnerClock<'_>,
    next_combat_id: &mut u64,
) -> TestResult {
    // Global's Soul War Quest/Spoiler calls for five Greedbeast kills and
    // destroying the Soul Sphere. Drive both before the credited boss hit.
    for _ in 0..greed::GREEDBEAST_KILLS_FOR_SPHERE {
        if let Some(due) = view
            .states
            .spell_states
            .lock()
            .await
            .soul_war_callbacks
            .greed_spawn_due_for_test(greed::GREEDBEAST)
        {
            clock.set(view.owner_now().get().max(due));
        }
        drive_greed_until(view, clock, async || {
            live_creature(view, greed::GREEDBEAST).await.is_some()
        })
        .await?;
        let beast = live_creature(view, greed::GREEDBEAST)
            .await
            .ok_or("scheduled Greedbeast")?;
        defeat_phase_creature(view, admitted, beast, greed::GREEDBEAST, next_combat_id).await?;
    }
    // Stay inside native sight when Greed teleports from its starting cell.
    let at = greed::GreedMinion::Greedbeast.spawn_position();
    relocate(
        view,
        admitted.runtime_actor.ok_or("current Greed player")?,
        admitted.game_session_id,
        Position {
            x: u16::try_from(at.x)?,
            y: u16::try_from(at.y)?,
            floor: -i8::try_from(at.floor)?,
        },
    )
    .await?;
    drive_greed_until(view, clock, async || {
        live_creature(view, greed::SOUL_SPHERE).await.is_some()
    })
    .await?;
    let sphere = live_creature(view, greed::SOUL_SPHERE)
        .await
        .ok_or("Greed's Soul Sphere")?;
    defeat_phase_creature(view, admitted, sphere, greed::SOUL_SPHERE, next_combat_id).await?;
    drive_greed_until(view, clock, async || {
        let Some(boss) = live_creature(view, greed::GOSHNARS_GREED).await else {
            return false;
        };
        view.runtime
            .lock()
            .await
            .companion_snapshot(boss)
            .is_ok_and(|snapshot| {
                !snapshot
                    .state
                    .policy
                    .damage_immunities
                    .iter()
                    .any(|kind| kind == "physical")
            })
    })
    .await
}

async fn live_creature(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    key: &str,
) -> Option<ExactActorRef> {
    let runtime = view.runtime.lock().await;
    runtime
        .current_live_creature_census()
        .ok()?
        .into_iter()
        .find(|actor| runtime.matches_live_creature_identity(*actor, key.as_bytes()))
}

async fn drive_greed_until(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    clock: &NativeOwnerClock<'_>,
    mut observed: impl AsyncFnMut() -> bool,
) -> TestResult {
    tokio::time::timeout(NATIVE_TURN_TIMEOUT, async {
        loop {
            let due = next_native_melee_deadline(view)
                .await?
                .max(view.owner_now().get());
            clock.set(due);
            if settle_monster_melee_at_until(view, due, &mut observed).await? {
                return Ok(());
            }
        }
    })
    .await
    .map_err(|_| "Greed's vulnerability phase did not advance")?
}

async fn step_off_megalomania_beam_axes(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
) -> TestResult {
    use oteryn_protocol_oteryn::world_spatial::StepDisposition;

    let player = admitted
        .runtime_actor
        .ok_or("Megalomania Instance player")?;
    let session = admitted.game_session_id;
    // This south-west floor is off both beam axes of the pinned Purple spawn.
    let room: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/encounters/soul-war-megalomania/source-room.json"
    ))?;
    let [x, y, z]: [i32; 3] = serde_json::from_value(room["source_entry"].clone())?;
    let target = MovementLocalPosition {
        x: x - 4,
        y: y + 1,
        floor: i16::try_from(z)?,
    };
    let route = {
        let runtime = view.runtime.lock().await;
        let start = runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position();
        assert_eq!(start.floor, target.floor);
        let occupied = runtime
            .visible_entities()
            .creatures
            .into_iter()
            .map(|c| runtime.read_actor_position(c.actor).map(|p| p.position()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(debug)?;
        super::srx3_primal_terminal::source_route(
            view.effective_movement_cells(),
            start,
            target,
            &occupied,
            false,
        )?
    };
    assert!(
        !route.is_empty(),
        "Megalomania requires real Instance movement"
    );
    let mut pause = None;
    for direction in route {
        if let Some(duration) = pause {
            tokio::time::sleep(duration).await;
        }
        let (step, duration) = view
            .ordinary_paced_step(player, session, direction, None, None)
            .await;
        assert_eq!(
            step.disposition,
            StepDisposition::Moved,
            "Megalomania sidestep"
        );
        pause = duration;
    }
    let runtime = view.runtime.lock().await;
    assert_eq!(
        runtime
            .read_actor_position(player)
            .map_err(debug)?
            .position(),
        target
    );
    Ok(())
}

async fn open_megalomania(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    next_combat_id: &mut u64,
) -> TestResult {
    // Global archive, Soul War Quest/Spoiler: "After a round of 4 Aspects
    // are killed, Goshnar's Megalomania becomes vulnerable for 70 seconds".
    for _ in 0..4 {
        let actor = await_creature(view, admitted, ASPECT).await?;
        keep_player_alive(view, admitted, ASPECT).await?;
        super::srx3_activity_source_fixture::drive_native_cycle(view).await?;
        defeat_phase_creature(view, admitted, actor, ASPECT, next_combat_id).await?;
    }
    Ok(())
}

async fn defeat_phase_creature(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &AdmittedSession,
    actor: ExactActorRef,
    key: &str,
    next_combat_id: &mut u64,
) -> TestResult {
    let player = admitted.runtime_actor.ok_or("current phase fight player")?;
    let session = admitted.game_session_id;
    let lineage = CommandRef::new(session, CommandId::new(*next_combat_id).map_err(debug)?);
    *next_combat_id += 1;
    let now = view.owner_now();
    {
        let mut runtime = view.runtime.lock().await;
        let damage = runtime.companion_snapshot(actor).map_err(debug)?.health;
        let hit = runtime
            .borrow_exact_actor_commit_at_us(now.get())
            .commit_swing_damage_for_bound_attacker(
                actor,
                player,
                lineage,
                0,
                OwnerDamageCommand {
                    target: key.as_bytes(),
                    occurrence: &[],
                    binding: if key == ASPECT {
                        b"w11-aspect"
                    } else {
                        b"w11-greed"
                    },
                    damage,
                },
            )
            .map_err(|error| format!("{key}: phase hit: {error:?}"))?;
        assert!(hit.applied && hit.health_after == 0);
        let contributor = runtime
            .borrow_combat_death()
            .top_damage_contributor(actor)
            .map_err(debug)?
            .present()
            .ok_or_else(|| format!("{key}: lethal phase hit needs a current player contributor"))?;
        assert_eq!(contributor.actor, player, "{key}");
        assert_eq!(contributor.session, session, "{key}");
        if key == ASPECT {
            // The Aspect has a native corpse row and this hit gives it player credit.
            // Its copied death needs the ordinary kill entry to own the corpse.
            let states = view.states.spell_states.try_lock().map_err(debug)?;
            let attack = view.states.attack.try_lock().map_err(debug)?;
            let activity = attack.shared_experience_cells();
            record_creature_kill(
                &mut runtime,
                KillSink {
                    prey: Some(&states),
                    activity: &activity,
                    queue: attack.kills(),
                    rewards: view.reward_table(),
                    charms: Some(view.imported_charms),
                },
                actor,
                crate::combat::CapturedRewardPrincipal {
                    character: contributor.character,
                    lease_generation: contributor.lease_generation,
                    session,
                    actor: player,
                },
                now.get() / 1_000,
                Some(now),
            );
            assert!(
                attack.kills().has_session(session),
                "{key}: actual lethal reward entry"
            );
        } else {
            let receipt = runtime
                .borrow_combat_death()
                .committed_lethal_receipt(actor)
                .map_err(debug)?;
            runtime
                .borrow_combat_death()
                .project_committed_lethal(receipt)
                .map_err(debug)?;
        }
        let head = runtime
            .next_source_creature_death()
            .map_err(debug)?
            .ok_or("copied phase-creature death")?;
        assert_eq!(head.actor(), actor);
    }
    let clock = NativeOwnerClock::new(view);
    clock.set(now.get());
    if key == ASPECT {
        settle_credited_death(view, session, actor, key).await
    } else {
        settle_phase_death(view, actor).await
    }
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
        if key == greed::GOSHNARS_GREED {
            assert!(
                !snapshot
                    .state
                    .policy
                    .damage_immunities
                    .iter()
                    .any(|kind| kind == "physical"),
                "the credited Greed hit must follow the vulnerability phase"
            );
        }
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

async fn settle_phase_death(
    view: &ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
) -> TestResult {
    tokio::time::timeout(NATIVE_TURN_TIMEOUT, async {
        view.root.await_ready().await?;
        assert!(
            view.drive_head_source_death().await,
            "the native owner must acknowledge the copied phase-creature death"
        );
        assert!(
            !view
                .runtime
                .lock()
                .await
                .has_pending_source_creature_deaths()
        );
        // The uncredited writer releases this exact pin after its terminal ACK.
        while view.runtime.lock().await.corpse_projection_pinned(actor) {
            view.root.await_ready().await?;
            let permit = view.queued_spell_lane().await?;
            assert!(matches!(
                view.drain_uncredited_source_corpse(&permit).await,
                Ok(crate::gameplay_transport::source_death::KillOutcome::Worked)
            ));
            tokio::task::yield_now().await;
        }
        assert!(
            view.states
                .spell_states
                .lock()
                .await
                .source_death_corpse
                .is_none(),
            "the uncredited corpse writer must clear its retained work"
        );
        Ok(())
    })
    .await
    .map_err(|_| "the native uncredited corpse writer did not acknowledge its projection")?
}
