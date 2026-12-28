//! The personal route stops after the survey. Shared World points belong to a different quest.
use super::{
    Dependencies, TestResult,
    fixture::{Harness, debug, id},
    kill_reward_e2e_fixtures::scenario_thread,
    m01b_explore_fixtures as explore, quest_world_callbacks_fixtures as callbacks,
    questpc7_native_deaths_fixtures as hunt,
};
use crate::foundation::ChannelContentPin;
use crate::gameplay_transport::{
    connection::FirstEntryOutcome,
    spell_premium_coordinator::{SpellPremiumCoordinator, purchase_fixture},
};
use oteryn_gameplay_quests::quest::loader::load_embedded_quest_state;
use std::time::Instant;

const ENTRY: &str = "m01b/deeplings-worldchange/s1/entry";

#[test]
fn survey_then_scout_kills_stop_before_deeper_access() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    let result = scenario_thread::run_async_with_stack(256 << 20, async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "deeplings_survey", false, false).await?;
        scenario_thread::with_fixture(h, play).await
    });
    eprintln!(
        "POSTGRES_CASE_COMPLETED deeplings_worldchange duration={:?} success={}",
        start.elapsed(),
        result.is_ok()
    );
    result
}

async fn play(h: &Harness) -> TestResult {
    let entry = callbacks::callback(ENTRY)?;
    let start = explore::start(ENTRY, entry.selector.position.ok_or("survey position")?);
    // Use the named creature and count from the plan only as test inputs.
    let plan: serde_json::Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/quests/missions/completion-binding-plan.json"
    )))?;
    let route = plan["records"]
        .as_array()
        .ok_or("quest plans")?
        .iter()
        .find(|row| row["quest"] == entry.quest)
        .ok_or("Deeplings plan")?;
    let stage = &route["stages"][1];
    assert_eq!(stage["stage_key"], "s2");
    let objective = &stage["event_identity_associations"];
    assert_eq!(objective["kind"], "kill");
    let scout = objective["targets"][0]["refs"][0]["key"]
        .as_str()
        .ok_or("Scout identity")?;
    let count = objective["count"]
        .as_u64()
        .filter(|n| *n > 0)
        .ok_or("Scout count")?;

    super::prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world_id = super::fence(1)?.runtime_scope.world_id();
    let (controller, activation) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(
            world_id,
            "content-1",
        )?;
    super::tutorial_vitals_fixture::publish_native_activation(h, &activation).await?;
    let generation = controller.active().ok_or("production generation")?;
    let world = explore::world(
        generation.native_gameplay().ok_or("native gameplay")?,
        ENTRY,
    )?;
    let cells = world
        .movement_cells(activation.qualified_room().movement_cells())
        .map_err(debug)?;
    let frame = activation.frame_binding().digest();
    let origin = crate::content::NativeEntryStart {
        x: i32::from(start.x),
        y: i32::from(start.y),
        floor: -i16::from(start.floor),
    };
    let pin = ChannelContentPin::from_activation(
        world_id,
        1,
        generation.identity().server_artifact_digest(),
        generation.identity().client_artifact_digest(),
        frame,
        world.map_revision_digest(),
        (origin.x, origin.y, origin.floor),
    );
    let room = activation
        .qualified_room()
        .bundle_view(cells.clone(), frame, world.map_revision_digest(), origin)
        .ok_or("Fiehonja room")?;
    let deps = Dependencies::with_content_and_capacity(
        pin,
        activation.qualified_room().clone(),
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        usize::try_from(count)? + 1,
    )?;
    let (consumer, clock, proof, _) = purchase_fixture::current(id(40));
    h.root
        .latch_premium_activation(
            &proof.activation_id,
            proof.switch_over_us,
            proof.switch_over_us + 60_000_000,
        )
        .await
        .map_err(debug)?;
    let premium =
        SpellPremiumCoordinator::new(consumer, Some(clock), Some(proof), Some(h.root.clone()));
    let mut owner = deps.owner(h, &authority);
    callbacks::scenario::install_rooms(&mut owner, &room, true);
    owner.active_generation = Some(generation);
    owner.movement_cells = (&cells).into();
    let source = load_embedded_quest_state("content-1").map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(source.catalogue().clone()));
    owner.premium_coordinator = Some(&premium);
    let mut admitted = deps.admitted;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    owner
        .runtime
        .lock()
        .await
        .initialize_first_entry_position(deps.actor)
        .map_err(debug)?;
    hunt::prepare_native_hunter(&owner, &admitted).await?;
    owner.admit_progression_session(&mut admitted).await;
    deps.initialize(&owner).await;
    owner.admit_premium(id(40), session);
    owner.admit_quest_session(&admitted).await;

    // Real STEP commands include stale World and absent Premium refusals, replay and re-entry.
    explore::exercise(&mut owner, &mut admitted, h, &entry).await?;
    let scout_track = stage["quest_transition_key"]
        .as_str()
        .ok_or("Scout transition")?
        .replacen("quest-transition/", "quest-progress/", 1);
    let first = admitted.continuity.next_command_id;
    for n in 0..count {
        // Stage each native Scout on the approach tile vacated by the player.
        let target = {
            let mut runtime = owner.runtime.lock().await;
            let hp = runtime
                .companion_policy(scout)
                .map_err(debug)?
                .maximum_health;
            let actor = runtime
                .admit_encounter_actor(scout, hp, callbacks::local(start))
                .map_err(debug)?;
            runtime
                .install_creature_policy(actor, scout)
                .map_err(debug)?;
            actor
        };
        hunt::lethal_creature(&owner, &admitted, target, first + n, scout).await?;
        let progress: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM game_character_xp_receipts),
                    (SELECT count(*) FROM game_character_quest_receipts WHERE transition_key=$1),
                    (SELECT coalesce(max(value),0) FROM game_character_quest_tracks WHERE track_key=$2),
                    (SELECT count(*) FROM game_character_quest_states
                     WHERE quest_key=$3 AND completed_character_revision IS NOT NULL)",
        )
        .bind(&entry.key)
        .bind(&scout_track)
        .bind(&entry.quest)
        .fetch_one(&h.pool)
        .await?;
        assert_eq!(
            progress,
            (i64::try_from(n + 1)?, 1, 0, 0),
            "survey only after Scout {}",
            n + 1
        );
    }
    eprintln!(
        "POSTGRES_CASE_OBSERVED {} survey=1 defeated={count} scout_credit=0 completed=false",
        entry.quest
    );
    Ok(())
}
