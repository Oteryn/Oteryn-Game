//! Player story: a drunk character asks for a step and may be led to another tile.
use super::full_world_support::*;
use oteryn_gameplay_domain::domain::condition::{ConditionValues, StatusKind};
use oteryn_gameplay_foundation::foundation::condition::{
    ApplicationFacts, ConditionDefinition, ConditionSourceKind,
};
use oteryn_simulation_determinism::{DecisionOccurrenceId, GameplayDecisionRoot};

/// Steps enough for the donor's 20% of redirected steps to show with a pinned roll.
const DRUNK_STEPS: usize = 100;

#[test]
fn a_drunk_player_is_led_off_the_requested_tile_and_a_sober_one_is_not_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("drunk-step", scenario)
}

/// One request along the line between the entry tile and its west neighbour; `true` when the player stands where the request points.
async fn went_as_asked(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    actor: ExactActorRef,
    session: GameSessionId,
) -> TestResult<bool> {
    owner.clock_origin = owner
        .clock_origin
        .checked_sub(Duration::from_secs(2))
        .ok_or("owner clock")?;
    let before = position(owner, actor).await?;
    let (direction, dx) = if before.x >= ENTRY.0 {
        (StepDirection::West, -1)
    } else {
        (StepDirection::East, 1)
    };
    let (outcome, _) = owner.paced_step(actor, session, direction).await;
    assert_ne!(
        outcome.disposition,
        StepDisposition::Rejected,
        "{outcome:?}"
    );
    assert!(owner.settle_step_publications(actor, session).await);
    let asked = MovementLocalPosition {
        x: before.x + dx,
        ..before
    };
    Ok(position(owner, actor).await? == asked)
}

fn scenario() -> TestResult {
    world_scenario!("drunk_step", |h,
                                   request,
                                   seal,
                                   authority,
                                   world_id,
                                   native,
                                   world,
                                   cells,
                                   room,
                                   pin,
                                   deps,
                                   actor,
                                   session,
                                   owner,
                                   fence,
                                   admitted| {
        let _ = (&request, &admitted);
        for step in 0..4 {
            assert!(
                went_as_asked(&mut owner, actor, session).await?,
                "sober step {step}"
            );
        }
        {
            let runtime = owner.runtime.lock().await;
            let mut states = owner.states.spell_states.lock().await;
            states.drunk_seed_fixture = Some([0; 32]);
            let root =
                GameplayDecisionRoot::from_bytes(runtime.content_pin().server_artifact_digest());
            let drunk = ConditionDefinition::new(
                "fixture.drunk",
                1,
                ConditionValues::TimedStatus {
                    kind: StatusKind::Drunk,
                    duration_ms: 600_000,
                },
            )
            .ok_or("drunk condition")?;
            states
                .get_mut(&runtime, actor, session)
                .ok_or("spell state")?
                .conditions
                .apply(
                    &drunk,
                    Some("fixture:drunk".to_owned()),
                    ConditionSourceKind::Field,
                    &[],
                    &ApplicationFacts {
                        now: owner.owner_now().get(),
                        base_speed: 100,
                        mana_shield_capacity: 0,
                        target_reentry_protected: false,
                        source_reentry_protected: false,
                        target_is_player: true,
                        decision_root: &root,
                        occurrence: DecisionOccurrenceId::from_bytes([77; 16]),
                    },
                )
                .map_err(debug)?;
        }
        let mut led_away = false;
        for _ in 0..DRUNK_STEPS {
            if !went_as_asked(&mut owner, actor, session).await? {
                led_away = true;
                break;
            }
        }
        assert!(led_away, "{DRUNK_STEPS} drunk steps all went as asked");
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}
