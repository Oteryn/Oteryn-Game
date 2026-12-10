use super::fixture::{Harness, debug, id, run};
use super::quest_world_callbacks_fixtures::{callback, local, wire, world_cells};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{NativeEntryStart, channel_content_pin::ChannelContentPin};
use crate::durability::quest_state::{QuestCause, QuestTransitionOutcome, QuestTransitionRequest};
use crate::foundation::{ChannelRuntimeV1, CommandId, CommandRef, GameSessionId, NodeId};
use crate::gameplay_transport::connection::FirstEntryOutcome;
use crate::gameplay_transport::spell_premium_coordinator::{
    SpellPremiumCoordinator, purchase_fixture,
};
use oteryn_gameplay_quests::quest::{
    QuestComparison, QuestEffect, QuestEffectKind, QuestTransition, loader,
    world_callbacks::Position,
};
use oteryn_gameplay_spell_rules::cast::{STAIRHOP_COOLDOWN_KEY, STAIRHOP_MICROS};
use oteryn_protocol_oteryn::world_spatial::{
    COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT, StepDirection, StepDisposition, decode_step_result,
    encode_step_intent,
};

#[test]
fn step_in_north_temple_ramp_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("north-temple-ramp", || {
        exercise("marapur-north-temple-ramp", false)
    })
}

#[test]
fn step_in_counterspell_passage_and_occupied_refusal_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("counterspell-barrier", || {
        for eligible in [false, true] {
            exercise("shattered-isles-energy-barrier-32576", eligible)?;
        }
        Ok(())
    })
}

fn exercise(name: &str, eligible: bool) -> TestResult {
    let held = name.starts_with("shattered-isles-energy-barrier-");
    let callback = if held {
        crate::gameplay_transport::quest_callbacks::held_counterspell_step_ins()?
            .into_iter()
            .find(|callback| callback.key.ends_with(name))
            .ok_or("held Counterspell barrier")?
    } else {
        callback(name)?
    };
    let source = callback.selector.position.ok_or("StepIn source")?;
    let landing = callback.failure_teleport;
    let (origin, direction) = if landing.is_some() {
        (
            Position {
                x: source.x + 1,
                ..source
            },
            StepDirection::West,
        )
    } else {
        (
            Position {
                x: source.x - 1,
                ..source
            },
            StepDirection::East,
        )
    };
    let expected = callback
        .teleport
        .or(landing.filter(|_| !eligible))
        .unwrap_or(source);
    run(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "qstep_step_in", false, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let mut deps = Dependencies::new()?;
        let (controller, activated) =
            super::death_ml_loss_composed_fixtures::production_generation_with_pin(
                deps.admitted.world_id,
                "content-1",
            )?;
        let generation = controller.active().ok_or("generation")?;
        let native = generation.native_gameplay().ok_or("native gameplay")?;
        let world = if let Some(binding) = &callback.selector.native {
            let destination = callback.teleport.ok_or("ramp landing")?;
            let native_landing = Position {
                y: source.y - 1,
                floor: destination.floor,
                ..source
            };
            // Ground, retained border slot, and the native north-ramp item.
            assert_eq!(binding.ordinal, 2);
            world_cells(
                &callback,
                source,
                100,
                1,
                &[],
                &[],
                Some((native, &[(source, u32::from(binding.appearance))])),
                &[native_landing],
            )?
        } else {
            world_cells(&callback, source, 100, 1, &[], &[], None, &[])?
        };
        let cells = world.movement_cells(activated.qualified_room().movement_cells())?;
        let frame = activated.frame_binding().digest();
        let origin = local(origin);
        deps.combat_room = Some(
            activated
                .qualified_room()
                .bundle_view(
                    cells.clone(),
                    frame,
                    world.map_revision_digest(),
                    NativeEntryStart {
                        x: origin.x,
                        y: origin.y,
                        floor: origin.floor,
                    },
                )
                .ok_or("qualified StepIn bundle room")?,
        );
        let server = generation.identity().server_artifact_digest();
        let client = generation.identity().client_artifact_digest();
        let pin = ChannelContentPin::from_activation(
            deps.admitted.world_id,
            1,
            server,
            client,
            frame,
            world.map_revision_digest(),
            (origin.x, origin.y, origin.floor),
        );
        let mut runtime = ChannelRuntimeV1::from_committed_assignment(
            deps.admitted.world_id,
            deps.admitted.channel_id,
            NodeId::decode(&id(1)).map_err(debug)?,
            1,
            1,
            1,
            "runtime-scope-assignment:1",
            2,
            pin,
        )
        .map_err(debug)?;
        let session = deps.admitted.game_session_id;
        let reserved = runtime.reserve_fresh_session(session).map_err(debug)?;
        deps.actor = runtime.commit_fresh_session(reserved).map_err(debug)?;
        runtime.initialize_first_entry_position(deps.actor)?;
        if let Some(landing) = landing {
            let other = GameSessionId::decode(&id(51)).map_err(debug)?;
            let reserved = runtime.reserve_fresh_session(other).map_err(debug)?;
            let other = runtime.commit_fresh_session(reserved).map_err(debug)?;
            runtime.initialize_pinned_test_position(other, local(landing))?;
        }
        deps.runtime = tokio::sync::Mutex::new(runtime);
        let premium = if held {
            let (consumer, clock, activation, _) = purchase_fixture::current(id(40));
            h.root
                .latch_premium_activation(
                    &activation.activation_id,
                    activation.switch_over_us,
                    activation.switch_over_us + 60_000_000,
                )
                .await?;
            Some(SpellPremiumCoordinator::new(
                consumer,
                Some(clock),
                Some(activation),
                Some(h.root.clone()),
            ))
        } else {
            None
        };
        let mut owner = deps.owner(&h, &authority);
        owner.premium_coordinator = premium.as_ref();
        if held {
            owner.admit_premium(id(40), session);
        }
        owner.active_generation = Some(generation);
        owner.movement_cells = (&cells).into();
        let mut catalogue = loader::load_embedded_quest_state("content-1")
            .map_err(debug)?
            .catalogue()
            .clone();
        if held {
            catalogue.add_fixture_read_only_world_callback(callback.clone())?;
        }
        owner.quest_catalogue = Some(std::sync::Arc::new(catalogue));
        let mut admitted = deps.admitted;
        admitted.runtime_actor = Some(deps.actor);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(|()| "fence")?
            .ok_or("character fence")?;
        admitted.item_fence = Some(fence.item_fence());
        deps.bind_lease(fence.item_fence()).await?;

        sqlx::query("INSERT INTO game_control_scope_grants VALUES(session_user,encode($1,'hex')::uuid,encode($2,'hex')::uuid,4)")
            .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice()).execute(&h.pool).await?;
        sqlx::query("SELECT game_content_record_activation(encode($1,'hex')::uuid,encode($2,'hex')::uuid,1,NULL,$3,$4,$5)")
            .bind(deps.admitted.world_id.as_bytes().as_slice()).bind(deps.admitted.channel_id.as_bytes().as_slice())
            .bind(server.as_slice()).bind(client.as_slice()).bind(frame.as_slice()).execute(&h.pool).await?;
            h.root
                .initialize_admission_equipment(
                    &authority,
                    &h.node,
                    &fence.item_fence(),
                    server,
                    request.operation(),
                )
                .await
                .map_err(debug)?;
        owner.admit_progression_session(&mut admitted).await;
        deps.initialize(&owner).await;
        if eligible {
            let guard = callback.storage.first().ok_or("Counterspell guard")?;
            let key = "oteryn:quest-transition/fixture/counterspell-completed";
            let catalogue = owner.quest_catalogue.as_deref().ok_or("quest catalogue")?;
            let minimum_level = catalogue
                .authored_bindings()
                .and_then(|bindings| {
                    bindings
                        .quests
                        .iter()
                        .find(|quest| quest.quest == callback.quest)
                })
                .and_then(|quest| quest.admission.as_ref())
                .ok_or("Shattered Isles admission")?
                .minimum_level;
            super::qengine_outfit_stories_fixtures::earn_level(
                &owner,
                &admitted,
                &authority,
                minimum_level,
            )
            .await?;
            let fence = owner
                .current_quest_fence(session)
                .await
                .map_err(|()| "fence")?
                .ok_or("leveled Counterspell fence")?;
            let catalogue = std::sync::Arc::new(
                catalogue
                    .with_fixture_transition(QuestTransition {
                        world_change: None,
                        key: key.into(),
                        quest: callback.quest.clone(),
                        effects: vec![QuestEffect {
                            track: guard.track.clone(),
                            from: QuestComparison::Any,
                            effect: QuestEffectKind::Set(guard.minimum),
                        }],
                        completes: false,
                        experience: None,
                    })
                    .map_err(debug)?,
            );
            let mut slot = owner.revision_sequencer.acquire(fence.character_id).await;
            let seeded = slot
                .commit_quest_transition_with_admission(
                    owner.root,
                    owner.character,
                    owner.holder,
                    fence,
                    QuestTransitionRequest {
                        transition_key: key.into(),
                        cause: QuestCause::Command(CommandRef::new(
                            session,
                            CommandId::new(admitted.continuity.next_command_id).map_err(debug)?,
                        )),
                    },
                    catalogue.clone(),
                    premium.as_ref().ok_or("Counterspell Premium gate")?,
                )
                .await
                .map_err(debug)?;
            assert!(
                matches!(seeded, QuestTransitionOutcome::Committed(_)),
                "Counterspell seed: {seeded:?}"
            );
            drop(slot);
            owner.quest_catalogue = Some(catalogue);
            admitted.item_fence = Some(
                owner
                    .current_quest_fence(session)
                    .await
                    .map_err(|()| "fence")?
                    .ok_or("seeded Counterspell fence")?
                    .item_fence(),
            );
        }
        owner.admit_quest_session(&admitted).await;
        let before = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await?;
        let command = admitted.continuity.next_command_id;
        let before_step = owner.owner_now().get();
        let response = wire(
            &owner,
            &mut admitted,
            command,
            COMMAND_TYPE_WORLD_ACTOR_STEP_INTENT,
            encode_step_intent(direction),
        )
        .await?;
        assert_eq!(
            decode_step_result(&response).map_err(debug)?,
            StepDisposition::Moved
        );
        assert_eq!(
            owner
                .runtime
                .lock()
                .await
                .read_actor_position(deps.actor)?
                .position(),
            local(expected)
        );
        {
            let runtime = owner.runtime.lock().await;
            let states = owner.states.spell_states.lock().await;
            let cooldown = states
                .get(&runtime, deps.actor, session)
                .ok_or("StepIn spell state")?
                .cooldowns
                .group_ready_at(STAIRHOP_COOLDOWN_KEY);
            if expected != source {
                let deadline = cooldown.ok_or("StepIn relocation did not start stairhop")?;
                assert!(
                    (before_step + STAIRHOP_MICROS..=owner.owner_now().get() + STAIRHOP_MICROS)
                        .contains(&deadline.get())
                );
            } else {
                assert_eq!(cooldown, None);
            }
        }
        let after = h
            .root
            .read_character_quest_state(&authority, fence.character_id)
            .await?;
        assert_eq!(before, after);
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
