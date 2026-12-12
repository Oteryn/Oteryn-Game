use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::srx3_activity_source_fixture::{SourceScene, install_scene, prepare_player};
use super::{Dependencies, TestResult};
use crate::content::bosses::activity_template::PinnedActivitySourceRoom;
use crate::creature_auto_attack::AttackError;
use crate::foundation::MovementLocalPosition;
use crate::gameplay_transport::ComposedFreshAdmission;
use oteryn_gameplay_encounters::bosses::source_callbacks::{
    source_callback_cast::{CallbackCastOwner, SourceCallbackCast},
    source_callback_intent,
};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_simulation_determinism::SemanticTimeMicros;
use std::future::{Future, poll_fn};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;

const CREATURE: &str = "oteryn:creature.foam_stalker";
const ABILITY: &str = "oteryn:ability.creature.foam_stalker.field-fill-foamsplash";

#[test]
fn srx3_foam_stale_target_advances_retained_pass_but_stale_owner_blocks_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        super::reset();
        let kind = PinnedActivitySourceRoom::BrainHead;
        let scene = SourceScene::new(
            kind,
            MovementLocalPosition {
                x: 31953,
                y: 32325,
                floor: 10,
            },
        )?;
        let deps = Dependencies::with_content_and_capacity(
            scene.pin.clone(),
            scene.room.clone(),
            crate::spell::cast::v1_spell_book().map_err(debug)?,
            8,
        )?;
        let h = Harness::create_with_admission_seed(admin, "srx3_callback_refusal", false, false)
            .await?;
        scenario_thread::with_fixture(h, async |h| {
            let evidence = super::house_transfer_fixtures::RecoverySource::start(h).await?;
            super::house_transfer_fixtures::prepare_owned_session(h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let mut owner = deps.owner(h, &authority);
            owner.evidence = &evidence.evidence;
            install_scene(&mut owner, &scene, kind)?;
            super::boss_activity_fixtures::issue_content_and_reset(h, &scene.pin).await?;
            let mut admitted = deps.admitted;
            prepare_player(h, &owner, &mut admitted, 2000).await?;
            let player = admitted.runtime_actor.ok_or("admitted Foam target")?;
            let native = owner
                .active_generation
                .and_then(|active| active.native_gameplay())
                .ok_or("native Foam profiles")?;
            let caster = {
                let mut runtime = owner.runtime.lock().await;
                native
                    .install_companion_policies(&mut runtime)
                    .map_err(debug)?;
                let origin = runtime
                    .read_actor_position(player)
                    .map_err(debug)?
                    .position();
                let cells = scene.room.movement_cells();
                let at = [(1, 0), (0, 1), (-1, 0), (0, -1)]
                    .into_iter()
                    .map(|(x, y)| MovementLocalPosition {
                        x: origin.x + x,
                        y: origin.y + y,
                        floor: origin.floor,
                    })
                    .find(|at| {
                        cells.index().lookup(
                            cells.scope(),
                            crate::content::LogicalCell {
                                x: at.x,
                                y: at.y,
                                z: i32::from(at.floor),
                            },
                        ) == Ok(crate::content::CollisionClass::Walkable)
                            && runtime.native_summon_cell_free(*at)
                    })
                    .ok_or("adjacent source cell for Foam")?;
                runtime
                    .spawn_arena_opponent(CREATURE, at, |r, p| {
                        Some(p == at && r.native_summon_cell_free(p))
                    })
                    .map_err(debug)?
            };
            exercise(&owner, caster, player, admitted.game_session_id).await
        })
        .await
    })
}

async fn exercise(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    caster: crate::foundation::ExactActorRef,
    player: crate::foundation::ExactActorRef,
    session: crate::foundation::GameSessionId,
) -> TestResult {
    let native = owner
        .active_generation
        .and_then(|active| active.native_gameplay())
        .ok_or("native Foam profiles")?;
    let record = native
        .creature_profiles()
        .records
        .iter()
        .find(|record| record.profile.target.key == CREATURE)
        .ok_or("native Foam creature")?;
    let ready = owner
        .states
        .spell_states
        .lock()
        .await
        .native_profile_pass
        .pause_before_native_for_test(Some(ABILITY));
    let start = owner.owner_now().get();
    let mut selected_at = None;
    for tick in 0..128 {
        let now = start + tick * 1_000_000;
        if drive_until_pause(owner, now, &ready).await? {
            selected_at = Some(now);
            break;
        }
    }
    let now = selected_at.ok_or("native AI selects the Foam callback")?;
    // Resume the same proposal first with a foreign cast owner and then with its target gone.
    let (pass, index, proposal, physical) = {
        let mut runtime = owner.runtime.lock().await;
        let mut states = owner.states.spell_states.lock().await;
        let pass = states
            .native_profile_pass
            .pending()
            .ok_or("retained Foam pass")?;
        let snapshot = states
            .native_profile_pass
            .snapshot_for_test()
            .ok_or("Foam cursor")?;
        assert_eq!(snapshot.observed_at_us, now);
        let index = snapshot.completed_physical;
        let (proposal, _) = snapshot
            .proposals
            .get(index)
            .ok_or("selected Foam proposal")?;
        assert_eq!(
            (
                proposal.issuer,
                proposal.target,
                proposal.ability.key.as_str()
            ),
            (caster, player, ABILITY)
        );
        assert_eq!(source_callback_intent::validate(&runtime, proposal), Ok(()));
        let physical = states
            .native_profile_pass
            .pause_after_physical_for_test(1)
            .map_err(|_| "pause after this proposal's physical consumer")?;
        let (foreign, _, _) =
            crate::gameplay_transport::actor_spell::tests::runtime_with_player(0x76);
        assert_ne!(
            foreign.binding().runtime_scope(),
            runtime.binding().runtime_scope()
        );
        let mut stale = CallbackCastOwner::new_current(&foreign).map_err(debug)?;
        let source = SourceCallbackCast::qualify_native(
            native,
            &record.profile.target,
            proposal.entry_index,
            proposal.list,
        )
        .map_err(debug)?
        .ok_or("native Foam callback")?;
        let stamp = runtime.issue_owner_work().map_err(debug)?;
        assert_eq!(
            stale.schedule_current(
                &runtime,
                stamp,
                &source,
                proposal,
                crate::foundation::owner_timer::SemanticTimeMicros::from_micros(now)
            ),
            Err(AttackError::StaleOwner),
        );
        states
            .native_callbacks
            .retained_owner()
            .try_lock()
            .map_err(debug)?
            .set_source_cast_owner_for_test(stale);
        (pass, index, proposal.clone(), physical)
    };
    assert!(
        !drive_until_pause(owner, now, &physical).await?,
        "StaleOwner must block the native consumer"
    );
    {
        let mut runtime = owner.runtime.lock().await;
        let states = owner.states.spell_states.lock().await;
        let pending = states
            .native_profile_pass
            .pending()
            .ok_or("StaleOwner retains its pass")?;
        assert!(Arc::ptr_eq(&pending, &pass));
        assert_eq!(
            states
                .native_profile_pass
                .snapshot_for_test()
                .ok_or("retained cursor")?
                .completed_physical,
            index
        );
        let current = CallbackCastOwner::new_current(&runtime).map_err(debug)?;
        states
            .native_callbacks
            .retained_owner()
            .try_lock()
            .map_err(debug)?
            .set_source_cast_owner_for_test(current);
        runtime
            .remove_terminal_session(session, player)
            .map_err(debug)?;
        assert_eq!(
            source_callback_intent::validate(&runtime, &proposal),
            Err(AttackError::StaleTarget)
        );
    }

    assert!(
        drive_until_pause(owner, now, &physical).await?,
        "StaleTarget must advance the retained Foam proposal through its physical consumer"
    );
    {
        let states = owner.states.spell_states.lock().await;
        let pending = states
            .native_profile_pass
            .pending()
            .ok_or("advanced Foam pass")?;
        assert!(Arc::ptr_eq(&pending, &pass));
        assert_eq!(
            states
                .native_profile_pass
                .snapshot_for_test()
                .ok_or("advanced cursor")?
                .completed_physical,
            index + 1
        );
        assert_eq!(
            states
                .native_callbacks
                .source_stage_done_for_test(caster)
                .await,
            None
        );
    }

    owner.root.await_ready().await?;
    owner
        .drain_monster_melee_at(SemanticTimeMicros::from_micros(now))
        .await;
    let (next, ready) = {
        let mut states = owner.states.spell_states.lock().await;
        assert!(
            !states.native_profile_pass.has_pending(),
            "the original pass completes"
        );
        let next = states.next_monster_ai_pass_us.max(now + 1);
        (
            next,
            states
                .native_profile_pass
                .pause_before_native_for_test(None),
        )
    };
    assert!(
        drive_until_pause(owner, next, &ready).await?,
        "the next pass reserves a fresh batch"
    );
    let states = owner.states.spell_states.lock().await;
    let fresh = states
        .native_profile_pass
        .pending()
        .ok_or("fresh pending batch")?;
    assert!(!Arc::ptr_eq(&fresh, &pass));
    assert_eq!(
        states
            .native_profile_pass
            .snapshot_for_test()
            .ok_or("fresh pass snapshot")?
            .observed_at_us,
        next
    );
    drop(states);
    owner.root.await_ready().await?;
    owner
        .drain_monster_melee_at(SemanticTimeMicros::from_micros(next))
        .await;
    Ok(())
}

async fn drive_until_pause(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    now: u64,
    signal: &tokio::sync::Notify,
) -> TestResult<bool> {
    owner.root.await_ready().await?;
    let mut reached = std::pin::pin!(signal.notified());
    let mut turn =
        std::pin::pin!(owner.drain_monster_melee_at(SemanticTimeMicros::from_micros(now)));
    Ok(tokio::time::timeout(
        Duration::from_secs(10),
        poll_fn(|cx| {
            if reached.as_mut().poll(cx).is_ready() {
                Poll::Ready(true)
            } else if turn.as_mut().poll(cx).is_ready() {
                Poll::Ready(false)
            } else {
                Poll::Pending
            }
        }),
    )
    .await?)
}
