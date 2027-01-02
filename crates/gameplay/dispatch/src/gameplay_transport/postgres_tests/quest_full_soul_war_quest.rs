//! Start with Spite (the five vices can be tackled in any order). The next
//! step needs HazardousPhantomDeath credit and the 20-kill entrance. Do not
//! bypass that puzzle by placing the player at the boss lever.
use super::fixture::{Harness, debug};
use super::kill_reward_e2e_fixtures::scenario_thread;
use super::rotten_blood_progression_fixtures::{place_npc, talk};
use super::soul_war_fixtures::current;
use super::{TestResult, reset};
use crate::foundation::MovementLocalPosition;
use oteryn_gameplay_quests::quest::soul_war::SoulWarState;
use oteryn_protocol_oteryn::world_spatial::{StepDirection, StepDisposition};
use std::time::{Duration, Instant};

#[derive(serde::Deserialize)]
struct Entrances {
    hunts: Vec<([i32; 3], [i32; 3])>,
    level: u32,
}

#[test]
fn soul_war_task_to_ebb_and_flow_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    let start = Instant::now();
    scenario_thread::run_async_with_stack(scenario_thread::LARGE_STACK_BYTES, journey)?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED soul_war_task_to_ebb_and_flow duration={:?}",
        start.elapsed()
    );
    Ok(())
}

async fn journey(admin: String) -> TestResult {
    reset();
    let entrances: Entrances = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../content/movement/soul-war-entrances.json"
    )))?;
    // Fandom, Hunt the Hazardous Phantoms, uses the middle fog portal.
    let &([x, y, z], landing) = entrances
        .hunts
        .get(entrances.hunts.len() / 2)
        .ok_or("middle portal")?;
    let approach = MovementLocalPosition {
        x,
        y: y - 1,
        floor: i16::try_from(z)?,
    };
    let scene = super::srx3_soul_war_world_fixture_fixtures::source_world(approach)?;
    let deps = scene.dependencies()?;
    let h = Harness::create_with_admission_seed(admin, "soul_war_ebb", false, false).await?;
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
        let active = scene.controller.active().ok_or("active world")?;
        owner.active_generation = Some(active);
        owner.rooms =
            crate::gameplay_transport::SeamRooms::new(Some(&scene.room), Some(&scene.room));
        super::boss_activity_fixtures::issue_content_and_reset(h, &scene.pin).await?;
        let mut admitted = deps.admitted;
        super::srx3_activity_source_fixture::prepare_player(
            h,
            &owner,
            &mut admitted,
            entrances.level,
        )
        .await?;
        owner.admit_quest_session(&admitted).await;
        let actor = admitted.runtime_actor.ok_or("world player")?;
        let session = admitted.game_session_id;
        let context = active
            .qualify_published_world_context(&scene.room, &scene.pin)
            .ok_or("published world")?;
        let frame = context.source_frame();
        super::first_step_statics::load_first_step_statics(&owner)?;
        let dialogue: serde_json::Value = serde_json::from_str(include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../content/dialogues/soul-war.json"
        )))?;
        let key = dialogue["records"][0]["declaration"]["identity"]["key"]
            .as_str()
            .ok_or("dialogue key")?
            .replacen("oteryn:dialogue.", "oteryn:", 1);
        let npc = place_npc(&owner, actor, session, &key).await?;
        let mut expected = SoulWarState::default();
        for accepted in [false, true] {
            if accepted {
                for (number, text) in (40..).zip(["hi", "task", "yes"]) {
                    owner.clock_origin = owner
                        .clock_origin
                        .checked_sub(Duration::from_secs(2))
                        .ok_or("action pace")?;
                    talk(&owner, actor, session, npc, number, text).await?;
                    expected.teleport_access = text == "yes";
                    let fence = current(&owner, session).await?;
                    assert_eq!(
                        h.root
                            .read_soul_war_state(owner.character, owner.holder, fence)
                            .await?,
                        expected,
                        "after {text}"
                    );
                }
            }
            let before = owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?;
            assert_eq!(before.position(), approach);
            let (step, _) = owner
                .ordinary_paced_step(actor, session, StepDirection::South, Some(before), None)
                .await;
            assert_eq!(step.disposition, StepDisposition::Moved);
            assert!(
                crate::gameplay_transport::within_operation(
                    tokio::time::Instant::now() + crate::durability::ROOT_RECOVERY_WINDOW,
                    owner.settle_step_publications(actor, session)
                )
                .await?
            );
            let pos = owner
                .runtime
                .lock()
                .await
                .read_actor_position(actor)
                .map_err(debug)?
                .position();
            assert_eq!(
                frame.source_position((pos.x, pos.y, pos.floor)),
                Some(if accepted { landing } else { [x, y - 1, z] })
            );
            let fence = current(&owner, session).await?;
            assert_eq!(
                h.root
                    .read_soul_war_state(owner.character, owner.holder, fence)
                    .await?,
                expected
            );
        }
        Ok(())
    })
    .await
}
