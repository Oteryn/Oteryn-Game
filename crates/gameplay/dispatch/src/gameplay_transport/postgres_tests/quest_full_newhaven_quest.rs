//! One character from the islet through both independent missions and the ferry.
use super::fixture::{Harness, debug, id, run};
use super::tutorial_vitals_fixture::{admit, native_asset_revisions, publish_native_activation};
use super::{Dependencies, TestResult, prepare_current_session};
use crate::content::NativeEntryStart;
use crate::content::channel_content_pin::ChannelContentPin;
use crate::foundation::WorldId;
use crate::gameplay_transport::capabilities::{OfferedCapability, SelectedCapabilities};
use crate::gameplay_transport::connection::{FirstEntryOutcome, FreshAdmissionAuthority};
use crate::gameplay_transport::quest_log::{QuestLogLines, QuestLogObservation};
use oteryn_protocol_oteryn::{
    tutorial_notices::CAPABILITY_TUTORIAL_NOTICES_V1,
    world_spatial::{StepDirection, StepDisposition},
};

use super::{
    classic_quests_fixtures::{install_positions, talk},
    explorer_society_journey_fixtures::relocate,
    quest_journey_document_fixtures::Action,
    questpc7_outfit_items_fixtures::quantity,
    questpc8_magic_sword_fixtures::raise_level,
};

use oteryn_gameplay_quests::{
    quest::world_callbacks::Position,
    tutorial::{FORCEFIELD_ARRIVAL, ISLET_TEMPLE, TutorialStep},
};
use oteryn_protocol_oteryn::world_object::UseDisposition;

#[test]
fn newhaven_both_missions_and_departure() -> TestResult {
    let Ok(admin) = std::env::var("OTERYN_TEST_POSTGRES_ADMIN_URL") else {
        return Ok(());
    };
    drop(admin);
    let started = std::time::Instant::now();
    super::kill_reward_e2e_fixtures::scenario_thread::run_with_stack(
        "newhaven-quest",
        256 << 20,
        scenario,
    )?;
    eprintln!(
        "POSTGRES_CASE_COMPLETED newhaven-quest duration={:?}",
        started.elapsed()
    );
    Ok(())
}

async fn xp(h: &Harness) -> TestResult<i64> {
    Ok(sqlx::query_scalar("SELECT total_experience FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?)
}

async fn stage(h: &Harness) -> TestResult<i16> {
    Ok(sqlx::query_scalar(
        "SELECT stage FROM game_character_viola WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?)
}

fn scenario() -> TestResult {
    run(async |admin| {
        let h = Harness::create_newhaven(admin, "newhaven_quest").await?;
        let result = play(&h).await;
        h.cleanup().await?;
        result
    })
}

async fn play(h: &Harness) -> TestResult {
    let request = prepare_current_session(h).await?;
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let world = WorldId::decode(&id(42)).map_err(debug)?;
    let (controller, pin) =
        super::death_ml_loss_composed_fixtures::production_generation_with_pin(world, "content-1")?;
    publish_native_activation(h, &pin).await?;
    let active = controller.active().ok_or("active generation")?;
    native_asset_revisions(h, active).await?;
    let native_room = pin.qualified_room();
    let native = active.native_gameplay().ok_or("native")?;
    let doc = super::quest_journey_document_fixtures::load("newhaven_quest")?;
    let book: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/quests/viola-book.json"
    ))?;
    let chest: Position = serde_json::from_value(book["position"].clone())?;
    let routes: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../../content/npcs/newhaven-routes.json"
    ))?;
    let (anna, route, (x, y, z), level): (String, String, (u16, u16, i8), u32) =
        serde_json::from_value(routes["departures"][0].clone())?;
    let destination = Position { x, y, floor: -z };
    let mut points = doc.map_points()?;
    points.extend([(chest.x, chest.y), (x, y)]);
    let map = super::qc_pinned_world::world_near(native, &points)?;
    let cells = map.movement_cells(native_room.movement_cells())?;
    let (x, y, floor) = ISLET_TEMPLE;
    let room = native_room
        .bundle_view(
            cells.clone(),
            pin.frame_binding().digest(),
            map.map_revision_digest(),
            NativeEntryStart { x, y, floor },
        )
        .ok_or("qualified Newhaven movement room")?;
    let channel_pin = ChannelContentPin::from_activation(
        world,
        pin.activation_sequence(),
        pin.identity().server_artifact_digest(),
        pin.identity().client_artifact_digest(),
        pin.frame_binding().digest(),
        map.map_revision_digest(),
        ISLET_TEMPLE,
    );
    let deps = Dependencies::with_content_and_capacity(
        channel_pin,
        room,
        crate::spell::cast::v1_spell_book().map_err(debug)?,
        5, // The player, three named NPCs and a live Muglex opponent.
    )?;
    let mut owner = deps.owner(h, &authority);
    owner.active_generation = Some(active);
    let lowered = oteryn_gameplay_quests::quest::loader::load_embedded_quest_state("content-1")
        .map_err(debug)?;
    owner.quest_catalogue = Some(std::sync::Arc::new(lowered.catalogue().clone()));
    let journal = oteryn_gameplay_quests::quest::log::loader::load_embedded_quest_log(&lowered)?;
    owner.quest_log_content = Some(QuestLogLines::new(journal.content).ok_or("quest log")?);
    owner.movement_cells = (&cells).into();
    let mut admitted = deps.admitted;
    Box::pin(owner.admit_progression_session(&mut admitted)).await;
    admit(&owner, &deps, &request).await?;
    admitted.first_entry = FirstEntryOutcome::Positioned;
    let session = admitted.game_session_id;
    owner.states.command_ingress.admit(session);
    let fence = owner
        .current_quest_fence(session)
        .await
        .map_err(debug)?
        .ok_or("gameplay fence")?;
    admitted.item_fence = Some(fence.item_fence());
    const OFFERS: &[OfferedCapability] = &[
        OfferedCapability {
            id: CAPABILITY_TUTORIAL_NOTICES_V1,
            requires: &[],
        },
        OfferedCapability {
            id: 504,
            requires: &[CAPABILITY_TUTORIAL_NOTICES_V1],
        },
    ];
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(OFFERS, &[CAPABILITY_TUTORIAL_NOTICES_V1, 504])
            .ok_or("tutorial capabilities")?;
    owner.required_capabilities =
                crate::gameplay_transport::world_required_capabilities::BoundRequiredCapabilities::for_channel_boot(
                    &[], fence.runtime_scope, fence.scope_ownership_generation.get(), "policy-1", OFFERS,
                ).map_err(debug)?;

    let initial = owner
        .tutorial_progress(fence)
        .await
        .map_err(debug)?
        .ok_or("initial progress")?;
    assert_eq!(initial.progress.step, TutorialStep::Islet);
    let step = async |direction| {
        let (outcome, _) = owner
            .tutorial_paced_step(deps.actor, session, direction)
            .await;
        outcome.disposition
    };
    assert_eq!(step(StepDirection::West).await, StepDisposition::Blocked);
    for direction in [
        StepDirection::South,
        StepDirection::East,
        StepDirection::East,
        StepDirection::East,
        StepDirection::East,
    ] {
        assert_eq!(step(direction).await, StepDisposition::Moved);
    }
    let landing = super::l6_paradox_native_fixtures::at(&owner, &admitted).await?;
    assert_eq!(
        (
            i32::from(landing.x),
            i32::from(landing.y),
            -i16::from(landing.floor)
        ),
        FORCEFIELD_ARRIVAL
    );
    let island = owner
        .tutorial_progress(fence)
        .await
        .map_err(debug)?
        .ok_or("arrival")?;
    assert_eq!(island.progress.step, TutorialStep::Island);
    assert!(island.progress.hunting && island.progress.corruptor);
    let chosen = owner
        .tutorial_vocation_wire(admitted, &[1])
        .await
        .ok_or("knight selection")?;
    assert_eq!(
        oteryn_protocol_oteryn::tutorial_vocation::Observation::decode(&chosen)
            .ok_or("vocation")?
            .chosen,
        1
    );
    owner.admit_quest_session(&admitted).await;
    super::questpc7_native_deaths_fixtures::prepare_native_hunter(&owner, &admitted).await?;
    raise_level(&owner, &admitted, doc.level.ok_or("starting level")?, 201).await?;
    let guard = doc.talks_to().into_iter().next().ok_or("guard")?;
    let viola = crate::gameplay_transport::npc_command::VIOLA;
    let g = doc.npc_cell(guard)?;
    let v = doc.npc_cell(viola)?;
    let a = doc.npc_cell(&anna)?;
    let [gustavo, librarian, ferry] =
        install_positions(&owner, &admitted, [guard, viola, &anna], [g, v, a]).await?;
    let beside = |p: Position| Position { x: p.x - 1, ..p };
    let mut credit = 0;
    let mut reward_xp = None;
    for step in &doc.steps {
        eprintln!("Newhaven {}", step.label);
        match &step.action {
            Action::Walk(cell, reach) => {
                relocate(
                    &owner,
                    &admitted,
                    if *reach == 0 { *cell } else { beside(*cell) },
                )
                .await?
            }
            Action::Talk { text, reply, .. } => {
                let before = xp(h).await?;
                let command = 100 + credit;
                talk(&mut owner, &admitted, gustavo, command, "hi").await?;
                assert_eq!(
                    talk(&mut owner, &admitted, gustavo, command + 1, text).await?,
                    [reply.as_str()]
                );
                if credit == 0 {
                    assert_eq!(quantity(h, 52732).await?, 0);
                } else {
                    assert_eq!(credit, 20);
                    assert_eq!(quantity(h, 52732).await?, 1);
                    assert_eq!(xp(h).await?, before + 800);
                    assert_eq!(
                        talk(&mut owner, &admitted, gustavo, command + 2, text).await?,
                        [doc.again.as_deref().ok_or("thanks")?]
                    );
                    assert_eq!(quantity(h, 52732).await?, 1);
                    assert_eq!(xp(h).await?, before + 800);
                    reward_xp = Some(before + 800);
                }
            }
            Action::Kill(creature, count) => {
                if credit == 0 {
                    let hunt: serde_json::Value = serde_json::from_str(include_str!(
                        "../../../../../../content/npcs/tutorial-hunting.json"
                    ))?;
                    let (x, y, z): (u16, u16, i8) =
                        serde_json::from_value(hunt["hunting"][0].clone())?;
                    let site = super::l6_paradox_native_fixtures::at(&owner, &admitted).await?;
                    relocate(
                        &owner,
                        &admitted,
                        Position {
                            x,
                            y: y + 1,
                            floor: -z,
                        },
                    )
                    .await?;
                    assert_eq!(
                        owner
                            .tutorial_paced_step(deps.actor, session, StepDirection::North)
                            .await
                            .0
                            .disposition,
                        StepDisposition::Moved
                    );
                    let hunting_fence = owner
                        .current_quest_fence(session)
                        .await
                        .map_err(debug)?
                        .ok_or("hunting fence")?;
                    assert!(
                        !owner
                            .tutorial_progress(hunting_fence)
                            .await
                            .map_err(debug)?
                            .ok_or("hunting")?
                            .progress
                            .hunting
                    );
                    relocate(&owner, &admitted, site).await?;
                }

                for _ in 0..*count {
                    credit += 1;
                    super::creature_death_fixtures::death(
                        &owner,
                        &admitted,
                        creature,
                        1000 + credit,
                    )
                    .await
                    .map_err(|error| format!("{creature} kill {credit}: {error}"))?;
                }
            }
            _ => return Err("unexpected Newhaven action".into()),
        }
        if let Some(tracks) = step
            .tracks
            .as_ref()
            .or_else(|| reward_xp.map(|_| &doc.tracks))
        {
            owner.refresh_quest_session(session, false).await;
            let QuestLogObservation::Changed(source) =
                owner.observe_quest_log(deps.actor, session, None).await
            else {
                return Err("Newhaven journal unavailable".into());
            };
            let (index, _) = source
                .titles()
                .into_iter()
                .find(|(_, title)| title == "Newhaven Quest")
                .ok_or("Newhaven title")?;
            let line = source
                .content
                .0
                .line(&*source.copy, index)
                .ok_or("Newhaven journal hidden")?;
            let mission = line
                .missions
                .iter()
                .find(|m| m.name == "Protect the Village")
                .ok_or("Gustavo mission")?;
            assert_eq!(mission.done, reward_xp.is_some());
            assert_eq!(
                mission.text,
                "Defeat 20 Muglex Clan goblins and report to Gustavo the Guard for a Guardian Ring and 800 experience points."
            );
            for (key, value) in tracks {
                assert_eq!(source.copy.track_value(key), Some(*value), "journal {key}");
                let held:i64=sqlx::query_scalar("SELECT value FROM game_character_quest_tracks WHERE character_id=encode($1,'hex')::uuid AND track_key=$2").bind(id(41).as_slice()).bind(key).fetch_one(&h.pool).await?;
                assert_eq!(held, *value, "{key}");
            }
        }
    }
    let before = reward_xp.ok_or("missing Gustavo report")?;
    eprintln!("Newhaven Lost Wisdom");
    relocate(&owner, &admitted, beside(v)).await?;
    talk(&mut owner, &admitted, librarian, 200, "hi").await?;
    talk(&mut owner, &admitted, librarian, 201, "mission").await?;
    talk(&mut owner, &admitted, librarian, 202, "yes").await?;
    assert_eq!(stage(h).await?, 1);
    talk(&mut owner, &admitted, librarian, 203, "mission").await?;
    assert!(
        talk(&mut owner, &admitted, librarian, 204, "yes")
            .await?
            .join(" ")
            .contains("Have you found")
    );
    assert_eq!(stage(h).await?, 1);
    assert_eq!(quantity(h, 3572).await?, 0);
    assert_eq!(xp(h).await?, before);
    let approach = |p: Position| {
        [
            StepDirection::West,
            StepDirection::North,
            StepDirection::South,
            StepDirection::East,
        ]
        .into_iter()
        .filter_map(|dir| super::quest_journey_document_fixtures::toward(p, dir))
        .find(|cell| super::classic_quest_native_fixtures::walkable(&owner, *cell))
        .ok_or_else(|| format!("no walkable approach to {p:?}"))
    };
    let inside = approach(a)?;
    let mines = approach(chest)?;
    eprintln!("Newhaven Book of Wisdom from {mines:?}");
    relocate(&owner, &admitted, mines).await?;
    let target = super::reward_journey_fixtures::object(
        &map,
        crate::map::overlay::TilePos {
            x: chest.x,
            y: chest.y,
            floor: chest.floor,
        },
        serde_json::from_value(book["appearance"].clone())?,
        None,
    )?;
    for expected in [UseDisposition::Committed, UseDisposition::NothingToUse] {
        let command = admitted.continuity.next_command_id;
        assert_eq!(
            super::questpc8_authored_programmes_fixtures::use_target(
                &mut owner,
                &mut admitted,
                command,
                &target
            )
            .await?,
            expected
        );
    }
    assert_eq!(quantity(h, 51977).await?, 1);
    relocate(&owner, &admitted, beside(v)).await?;
    talk(&mut owner, &admitted, librarian, 205, "hi").await?;
    talk(&mut owner, &admitted, librarian, 206, "mission").await?;
    talk(&mut owner, &admitted, librarian, 207, "yes").await?;
    assert_eq!(stage(h).await?, 2);
    assert_eq!(quantity(h, 51977).await?, 0);
    assert_eq!(quantity(h, 3572).await?, 1);
    assert_eq!(xp(h).await?, before + 800);
    assert!(
        talk(&mut owner, &admitted, librarian, 208, "mission")
            .await?
            .join(" ")
            .contains("already helped")
    );
    assert_eq!(quantity(h, 3572).await?, 1);
    assert_eq!(xp(h).await?, before + 800);

    // Prepare only any remaining training needed for the ferry.
    eprintln!("Newhaven ferry");
    let current:i64=sqlx::query_scalar("SELECT level FROM game_character_progression_state WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    if current < i64::from(level) {
        raise_level(&owner, &admitted, level, 202).await?;
    }
    // Crystal on_use_newhaven.lua registers both sealed doors. Locate them in the
    // published ferry house. The current server has no corresponding USE transition.
    for appearance in [51777, 51778] {
        let door = (a.x..a.x + 8)
            .flat_map(|x| {
                (a.y..=a.y + 1).map(move |y| crate::map::overlay::TilePos {
                    x,
                    y,
                    floor: a.floor,
                })
            })
            .find(|p| {
                map.base().tile(p.x, p.y, p.floor).is_some_and(|tile| {
                    super::qc_pinned_world::ordinal(tile, appearance, None).is_ok()
                })
            })
            .ok_or("sealed ferry door")?;
        let outside = Position {
            x: door.x + 1,
            y: door.y,
            floor: door.floor,
        };
        relocate(&owner, &admitted, outside).await?;
        let target = super::reward_journey_fixtures::object(&map, door, appearance, None)?;
        let command = admitted.continuity.next_command_id;
        let result = super::questpc8_authored_programmes_fixtures::use_target(
            &mut owner,
            &mut admitted,
            command,
            &target,
        )
        .await?;
        eprintln!("Ferry door {appearance}: {result:?}");
        assert_eq!(result, UseDisposition::NothingToUse);
        assert_eq!(
            super::l6_paradox_native_fixtures::at(&owner, &admitted).await?,
            outside
        );
    }
    // GAP: prepare a position inside to verify Anna independently of the sealed doors.
    relocate(&owner, &admitted, inside).await?;
    talk(&mut owner, &admitted, ferry, 300, "hi").await?;
    talk(&mut owner, &admitted, ferry, 301, "passage").await?;
    talk(&mut owner, &admitted, ferry, 302, "yes").await?;
    assert_eq!(
        super::l6_paradox_native_fixtures::at(&owner, &admitted).await?,
        destination
    );
    let arrived: String = sqlx::query_scalar(
        "SELECT route FROM game_newhaven_travel_receipts WHERE arrived_at IS NOT NULL",
    )
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(arrived, route);
    let departed:(i16,bool,bool)=sqlx::query_as("SELECT step,hunting,corruptor FROM game_character_tutorial WHERE character_id=encode($1,'hex')::uuid").bind(id(41).as_slice()).fetch_one(&h.pool).await?;
    assert_eq!(departed, (3, false, false));
    Ok(())
}
