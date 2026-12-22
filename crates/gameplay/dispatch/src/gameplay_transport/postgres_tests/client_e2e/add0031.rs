use super::super::death_ml_loss_composed_fixtures::production_generation_with_pin;
use super::super::fixture::{Harness, debug, id};
use super::super::kill_reward_e2e_fixtures::scenario_thread;
use super::super::tutorial_vitals_fixture::{
    admit, native_asset_revisions, publish_native_activation,
};
use super::super::{Dependencies, TestResult, prepare_current_session};
use super::support;
use crate::foundation::{ChannelContentPin, MovementLocalPosition, WorldId};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities,
    connection::{FirstEntryOutcome, FreshAdmissionAuthority},
};
use oteryn_client_runtime::tutorial_notices::{self, Notice};
use oteryn_gameplay_quests::tutorial::HOLE_TEXT;
use oteryn_session::{SessionError, SessionEvent, StepDirection, StepDisposition};

#[test]
fn client_e2e_add0031_hole_refusal_and_forcefield_hint_follow_durable_progress() -> TestResult {
    scenario_thread::run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "client_tutorial", true, false).await?;
        let request = prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let world = WorldId::decode(&id(42)).map_err(debug)?;
        let (controller, pin) = production_generation_with_pin(world, "content-1")?;
        publish_native_activation(&h, &pin).await?;
        let active = controller.active().ok_or("generation")?;
        native_asset_revisions(&h, active).await?;
        let room = pin.qualified_room().clone();
        let channel = ChannelContentPin::from_activation(
            world,
            pin.activation_sequence(),
            pin.identity().server_artifact_digest(),
            pin.identity().client_artifact_digest(),
            pin.frame_binding().digest(),
            room.map_revision_digest(),
            (32534, 32513, 7),
        );
        let deps = Dependencies::with_content(
            channel,
            room,
            crate::spell::cast::v1_spell_book().map_err(debug)?,
        )?;
        let mut owner = deps.owner(&h, &authority);
        owner.active_generation = Some(active);
        let mut admitted = deps.admitted;
        owner.admit_progression_session(&mut admitted).await;
        admit(&owner, &deps, &request).await?;
        let store =
            crate::durability::fresh_admission::FreshAdmissionStore::from_root(h.root.clone());
        admitted.item_fence = crate::gameplay_transport::item_fence_of(
            store.current_session_at(admitted.game_session_id).await?.0,
        );
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities =
            SelectedCapabilities::select(owner.offered_capabilities(), &[13, 31])
                .ok_or("tutorial capabilities")?;
        assert!(admitted.continuity.selected_capabilities.contains(31));
        let progress = async || -> TestResult<(i64, i16, bool, bool)> {
            Ok(sqlx::query_as("SELECT version,step,hunting,corruptor FROM game_character_tutorial WHERE character_id=encode($1,'hex')::uuid")
                .bind(id(41).as_slice()).fetch_one(&h.pool).await?)
        };
        support::play_selected(&owner, admitted, async |mut session| {
            let before = progress().await?;
            assert_eq!((before.1, before.2, before.3), (1, false, false));
            let position = session.world_spatial().actor_position;
            let blocked = session.step(StepDirection::West).await?;
            assert_eq!(blocked.disposition, StepDisposition::Blocked);
            assert_eq!(session.world_spatial().actor_position, position);
            assert_eq!(
                notice(&mut session).await?,
                Notice::Tutorial(HOLE_TEXT.into())
            );
            assert_eq!(progress().await?, before);

            // Stage the Portal arrival through the movement owner, as in the vocation
            // dispatch fixture: this entry room has no walkable Newhaven cells.
            {
                let mut runtime = deps.runtime.lock().await;
                let mut movement = runtime.borrow_movement_position();
                let mut at = movement.read(deps.actor).map_err(debug)?;
                for x in 32535..=32544 {
                    at = movement
                        .commit_cardinal(at, MovementLocalPosition { x, ..at.position() })
                        .map_err(debug)?;
                }
                for y in 32514..=32515 {
                    at = movement
                        .commit_cardinal(at, MovementLocalPosition { y, ..at.position() })
                        .map_err(debug)?;
                }
            }
            assert_eq!(progress().await?, before);
            // The served step reconciles the tutorial position itself (the test does not),
            // and the arrival cell is outside the room, so the step does not move.
            let forcefield = session.step(StepDirection::East).await?;
            assert_ne!(forcefield.disposition, StepDisposition::Moved);
            assert_eq!(
                notice(&mut session).await?,
                Notice::Tutorial("Tutorial: choose your vocation to begin your adventure.".into())
            );
            assert_eq!(progress().await?, (before.0 + 1, 2, true, true));
            Ok(())
        })
        .await?;
        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await
    })
}

async fn notice(session: &mut support::Client) -> TestResult<Notice> {
    let deadline = tokio::time::Instant::now() + support::WAIT;
    const TIMED_OUT: &str = "timed out waiting for the tutorial notice";
    loop {
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            return Err(TIMED_OUT.into());
        }
        let events = match session.wait_for_events(remaining).await {
            Ok(events) => events,
            Err(SessionError::Timeout("pushed domain event")) => return Err(TIMED_OUT.into()),
            Err(error) => return Err(error.into()),
        };
        for event in events {
            if let SessionEvent::TutorialNotice(delta) = event {
                return Ok(tutorial_notices::tutorial(delta.value));
            }
        }
    }
}
