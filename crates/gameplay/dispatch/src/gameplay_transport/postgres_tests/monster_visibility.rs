//! What a nearby player is shown of a monster that hides itself or its health.
use super::fixture::{Harness, debug, id, run};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::{ActiveGeneration, NativeEntryContentPin};
use crate::foundation::{
    ChannelContentPin, ChannelRuntimeV1, ExactActorRef, MovementLocalPosition,
};
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::SelectedCapabilities;
use crate::gameplay_transport::connection::FreshAdmissionAuthority;
use crate::gameplay_transport::world_spatial::{ChannelEntity, VisibleKind};
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use std::time::Duration;

/// The donor's `jellyfish.lua` casts `invisible` on itself for 10 seconds.
const JELLYFISH: &str = "oteryn:creature.jellyfish";
const INVISIBLE_FOR: Duration = Duration::from_secs(10);

fn cell(x: i32) -> MovementLocalPosition {
    MovementLocalPosition {
        x,
        y: 12,
        floor: -7,
    }
}

fn on_postgres(scenario: fn() -> TestResult) -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || scenario().map_err(|error| error.to_string()))?
        .join()
        .map_err(|_| "monster visibility test thread panicked")??;
    Ok(())
}

/// The player at `cell(0)` and one source-spawned creature of each key from `cell(2)` east.
fn arena(
    active: &ActiveGeneration,
    pin: &NativeEntryContentPin,
    keys: &[&str],
) -> TestResult<(Dependencies, Vec<ExactActorRef>)> {
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let mut deps = Dependencies::new()?;
    deps.room = pin.qualified_room().clone();
    deps.combat_room = Some(deps.room.clone());
    let mut runtime = ChannelRuntimeV1::from_committed_assignment(
        deps.admitted.world_id,
        deps.admitted.channel_id,
        crate::foundation::NodeId::decode(&id(1)).map_err(debug)?,
        1,
        1,
        1,
        "runtime-scope-assignment:1",
        8,
        ChannelContentPin::from_activation(
            deps.admitted.world_id,
            pin.activation_sequence(),
            active.identity().server_artifact_digest(),
            active.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            deps.room.map_revision_digest(),
            (2, 11, -7),
        ),
    )
    .map_err(debug)?;
    native
        .install_companion_policies(&mut runtime)
        .map_err(debug)?;
    let reservation = runtime
        .reserve_fresh_session(deps.admitted.game_session_id)
        .map_err(debug)?;
    deps.actor = runtime.commit_fresh_session(reservation).map_err(debug)?;
    runtime
        .initialize_source_pinned_lab_player_position(
            deps.actor,
            deps.admitted.game_session_id,
            cell(0),
        )
        .map_err(debug)?;
    let mut sources = Vec::new();
    for (x, key) in (2..).zip(keys) {
        let health = runtime.companion_policy(key).map_err(debug)?.maximum_health;
        sources.push((
            vec![(
                (x, 12, -7),
                60_000,
                (*key).to_owned(),
                u64::try_from(health)?,
                false,
            )],
            5_000,
        ));
    }
    runtime
        .begin_activation_spawn_sources(sources)
        .map_err(debug)?;
    let spawned = runtime
        .realize_activation_spawn_window(0)
        .map_err(debug)?
        .realized;
    assert_eq!(spawned, keys.len());
    let creatures = runtime.visible_entities().creatures;
    let actors = (2..)
        .zip(keys)
        .map(|(x, key)| {
            creatures
                .iter()
                .find(|entry| entry.position == cell(x))
                .map(|entry| entry.actor)
                .ok_or_else(|| format!("{key} did not spawn").into())
        })
        .collect::<TestResult<Vec<_>>>()?;
    deps.runtime = tokio::sync::Mutex::new(runtime);
    Ok((deps, actors))
}

/// The live projection of `actor` for the player, or `None` when the player does not see it.
async fn shown(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    player: ExactActorRef,
    actor: ExactActorRef,
) -> TestResult<Option<ChannelEntity>> {
    Ok(owner
        .observe_projected_entities(player, SelectedCapabilities::NONE)
        .await
        .map_err(debug)?
        .entities
        .into_iter()
        .find(|entry| entry.identity == actor.placement_identity()))
}

#[test]
fn a_monster_that_turns_invisible_leaves_the_view_and_returns_when_it_ends_postgres() -> TestResult
{
    on_postgres(|| {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "monster_invisible", true, false)
                .await?;
            prepare_current_session(&h).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
            let active = controller.active().ok_or("active generation")?;
            let (deps, creatures) = arena(active, &pin, &[JELLYFISH])?;
            let jellyfish = creatures[0];
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            owner.movement_cells = (deps.room.movement_cells()).into();
            {
                let runtime = deps.runtime.lock().await;
                owner
                    .states
                    .spell_states
                    .lock()
                    .await
                    .initialize(
                        &runtime,
                        deps.actor,
                        deps.admitted.game_session_id,
                        crate::spell::cast::CharacterCastFacts {
                            max_health: 100_000,
                            ..crate::gameplay_transport::actor_spell::tests::FACTS
                        },
                        (0, 0),
                        owner.owner_now(),
                    )
                    .ok_or("player spell state")?;
            }
            let before = shown(&owner, deps.actor, jellyfish)
                .await?
                .ok_or("the jellyfish is not visible at first")?;
            assert_eq!(before.kind, VisibleKind::Creature);

            // Its own turns cast it: 15% of the 2-second defence turns.
            let mut hidden = false;
            for _ in 0..200 {
                owner.clock_origin -= Duration::from_secs(1);
                owner.drain_monster_melee().await;
                if shown(&owner, deps.actor, jellyfish).await?.is_none() {
                    hidden = true;
                    break;
                }
            }
            assert!(hidden, "no cast of the jellyfish hid it from the player");

            // No turn runs meanwhile, so it returns only because the condition ended.
            owner.clock_origin -= INVISIBLE_FOR;
            let after = shown(&owner, deps.actor, jellyfish)
                .await?
                .ok_or("the jellyfish did not return")?;
            assert_eq!(
                (after.identity, after.generation),
                (before.identity, before.generation)
            );
            Ok(())
        })
    })
}

#[test]
fn a_wounded_monster_with_hidden_health_shows_the_mark_and_a_full_bar_postgres() -> TestResult {
    on_postgres(|| {
        run(async |admin| {
            let h = Harness::create(admin, "monster_hidden_health", true).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let world = crate::foundation::WorldId::decode(&id(42)).map_err(debug)?;
            let (controller, pin) =
                crate::content::native_gameplay::test_support::activated_loop_monster(world, false);
            let active = controller.active().ok_or("active generation")?;
            let policies = active
                .native_gameplay()
                .ok_or("native gameplay")?
                .policies()
                .policies();
            let secret = policies
                .iter()
                .find(|policy| policy.flags.health_hidden && !policy.is_familiar)
                .ok_or("the creature data has no monster with hidden health")?;
            let keys = [secret.definition_key.as_str(), "oteryn:creature.rat"];
            let (deps, creatures) = arena(active, &pin, &keys)?;
            {
                let mut runtime = deps.runtime.lock().await;
                for (actor, key) in creatures.iter().zip(keys) {
                    let maximum = runtime.companion_policy(key).map_err(debug)?.maximum_health;
                    runtime
                        .set_test_creature_health(*actor, maximum / 2)
                        .map_err(debug)?;
                }
            }
            let mut owner = deps.owner(&h, &authority);
            owner.active_generation = Some(active);
            deps.initialize(&owner).await;
            let mut bars = Vec::new();
            for actor in creatures {
                let entity = shown(&owner, deps.actor, actor)
                    .await?
                    .ok_or("creature not visible")?;
                bars.push((entity.source_icons.health_hidden(), entity.health_percent));
            }
            assert_eq!(bars, [(true, 100), (false, 50)], "{keys:?}");
            Ok(())
        })
    })
}
