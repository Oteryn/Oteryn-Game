//! Norman's three jobs and bonus through the production NPC, USE and combat owners.
use super::fixture::{Harness, debug, id};
use super::full_world_support::{position, relog_quest_journey, venore_journey_log};
use super::questpc8_authored_programmes_fixtures::{object_target, step};
use super::questpc8_venore_fixtures::{
    MACHINES, arrive_near, arrive_with_range, carry, experience, install_npcs, oil_machine,
    progress, quantity, refresh, report, say, say_refused,
};
use super::{AdmittedSession, ComposedFreshAdmission, TestResult};
use crate::gameplay_transport::{
    capabilities::SelectedCapabilities, connection::FreshAdmissionAuthority,
};
use crate::map::overlay::TilePos;
use oteryn_gameplay_entities::content_adapters::NativeGameplayRuntimeExt;
use oteryn_protocol_oteryn::{world_object::UseDisposition, world_spatial::StepDirection};

pub(super) async fn exercise(
    owner: &mut ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    h: &Harness,
    journal_index: u32,
) -> TestResult {
    owner
        .active_generation
        .and_then(|generation| generation.native_gameplay())
        .ok_or("native Venore content")?
        .install_companion_policies(&mut *owner.runtime.lock().await)
        .map_err(debug)?;
    admitted.continuity.selected_capabilities =
        SelectedCapabilities::select(owner.offered_capabilities(), &[3, 4, 6, 11, 15, 16, 18])
            .ok_or("Venore journey capabilities")?;
    let [norman, scott, frank] = install_npcs(owner, admitted).await?;
    let mut command = admitted.continuity.next_command_id;
    let before_coins = (quantity(h, 3035).await?, quantity(h, 3031).await?);
    venore_journey_log(owner, admitted, &mut command, journal_index, None).await?;
    say_refused(owner, admitted, norman, &mut command, "maintenance").await?;
    assert_eq!(progress(h, "maintenance/stage").await?, -1);
    carry(owner, admitted, 3003, 710).await?;
    say_refused(owner, admitted, norman, &mut command, "maintenance").await?;
    assert_eq!(progress(h, "maintenance/stage").await?, -1);
    carry(owner, admitted, 3457, 711).await?;

    let mut stages = [0; 3];
    for (index, job) in JOBS.into_iter().enumerate() {
        say(owner, admitted, norman, &mut command, &["hi", job, "yes"]).await?;
        assert_eq!(progress(h, &format!("{job}/stage")).await?, 1);
        stages[index] = 1;
        journal(owner, admitted, &mut command, journal_index, stages).await?;
    }
    for item in [17513, 17514, 17617] {
        assert_eq!(quantity(h, item).await?, 1);
    }

    for (index, (x, y, ordinal)) in MACHINES.into_iter().enumerate() {
        let at = TilePos { x, y, floor: -6 };
        arrive_with_range(owner, admitted, at, 2).await?;
        refresh(owner, admitted).await;
        let target = object_target(owner, at, ordinal)?;
        assert_eq!(
            oil_machine(owner, admitted, command, target).await?.0,
            UseDisposition::Committed
        );
        command += 1;
        assert_eq!(progress(h, &format!("machine-{}", index + 1)).await?, 1);
        journal(owner, admitted, &mut command, journal_index, stages).await?;
    }
    assert_eq!(quantity(h, 17513).await?, 1);
    for (npc, x, y, keyword, track, item) in [
        (scott, 33039, 32001, "grind stone", "scott", 17617),
        (frank, 33046, 32137, "pathfinder kit", "frank", 17514),
    ] {
        arrive_near(owner, admitted, TilePos { x, y, floor: -7 }).await?;
        say(owner, admitted, npc, &mut command, &["hi", keyword, "yes"]).await?;
        assert_eq!(progress(h, track).await?, 1);
        assert_eq!(quantity(h, item).await?, 0);
        journal(owner, admitted, &mut command, journal_index, stages).await?;
    }

    super::questpc8_mystery_geometry_fixtures::arrive(
        owner,
        admitted,
        TilePos {
            x: 33029,
            y: 32140,
            floor: -7,
        },
    )
    .await?;
    refresh(owner, admitted).await;
    step(owner, admitted, command, StepDirection::South).await?;
    command += 1;
    let at = position(owner, admitted.runtime_actor.ok_or("construction worker")?).await?;
    assert_eq!((at.x, at.y, at.floor), (33029, 32141, 8));
    refresh(owner, admitted).await;
    assert!(
        owner
            .refresh_quest_guardians(admitted.game_session_id)
            .await
    );
    let coryms = owner
        .quest_guardians_for_test("oteryn:quest-death/authored-venore-coryms")
        .await;
    assert_eq!(coryms.len(), 5);
    for (index, corym) in coryms.into_iter().enumerate() {
        let before_kill_xp = experience(h).await?;
        // Drive a real lethal damage command on the source guardian. Its native
        // death and progression owners must settle the Sabotage objective.
        super::grizzly_npc_fixtures::questpc8_campaign::lethal(
            owner,
            admitted,
            corym,
            "oteryn:creature.little_corym_charlatan",
            command,
            u16::try_from(index + 1)?,
        )
        .await?;
        assert_eq!(progress(h, "kills").await?, i64::try_from(index + 1)?);
        assert!(experience(h).await? > before_kill_xp);
        journal(owner, admitted, &mut command, journal_index, stages).await?;
    }

    let before_reward_xp = experience(h).await?;
    arrive_near(
        owner,
        admitted,
        TilePos {
            x: 33016,
            y: 32100,
            floor: -6,
        },
    )
    .await?;
    for (index, job) in JOBS.into_iter().enumerate() {
        report(owner, admitted, h, norman, &mut command, job).await?;
        stages[index] = 2;
        journal(owner, admitted, &mut command, journal_index, stages).await?;
    }
    say(
        owner,
        admitted,
        norman,
        &mut command,
        &["hi", "bonus", "yes"],
    )
    .await?;
    let expected_experience = before_reward_xp + 1000;
    let expected_coins = (before_coins.0 + 8, before_coins.1 + 200);
    journal(owner, admitted, &mut command, journal_index, [3; 3]).await?;
    assert_paid(h, expected_experience, expected_coins).await?;

    relog_quest_journey(owner, admitted, h).await?;
    owner.states.chat.admit(
        admitted.game_session_id,
        "Construction worker",
        owner.owner_now(),
    );
    owner.states.chat.set_npc_service(admitted.game_session_id);
    command = admitted.continuity.next_command_id;
    journal(owner, admitted, &mut command, journal_index, [3; 3]).await?;
    assert_paid(h, expected_experience, expected_coins).await?;
    for claim in ["maintenance", "pathfinder", "sabotage", "bonus"] {
        say_refused(owner, admitted, norman, &mut command, claim).await?;
    }
    assert_paid(h, expected_experience, expected_coins).await
}

const JOBS: [&str; 3] = ["maintenance", "pathfinder", "sabotage"];

async fn journal(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    command: &mut u64,
    index: u32,
    stages: [u8; 3],
) -> TestResult {
    let line = venore_journey_log(owner, admitted, command, index, Some(stages == [3; 3]))
        .await?
        .ok_or("Venore quest log line")?;
    let expected = [
        (
            "Maintenance",
            [
                "Oil the nine construction machines.",
                "Maintenance reported.",
                "Maintenance bonus paid.",
            ],
        ),
        (
            "Pathfinder",
            [
                "Deliver the grind stone and pathfinder kit.",
                "Deliveries reported.",
                "Pathfinder bonus paid.",
            ],
        ),
        (
            "Sabotage",
            [
                "Defeat five Little Corym Charlatans.",
                "Sabotage reported.",
                "Sabotage bonus paid.",
            ],
        ),
    ];
    let expected = expected
        .iter()
        .zip(stages)
        .enumerate()
        .filter(|(_, (_, stage))| *stage > 0)
        .map(|(index, ((name, texts), stage))| {
            Ok((
                u32::try_from(index)?,
                *name,
                texts[usize::from(stage - 1)],
                stage == 3,
            ))
        })
        .collect::<TestResult<Vec<_>>>()?;
    let observed: Vec<_> = line
        .missions
        .iter()
        .map(|mission| {
            (
                mission.mission_index,
                mission.name.as_str(),
                mission.text.as_str(),
                mission.done,
            )
        })
        .collect();
    assert_eq!(observed, expected);
    Ok(())
}

async fn assert_paid(h: &Harness, expected_experience: i64, coins: (i64, i64)) -> TestResult {
    for job in ["maintenance", "pathfinder", "sabotage"] {
        assert_eq!(progress(h, &format!("{job}/stage")).await?, 3);
        assert!(progress(h, &format!("{job}/last-report")).await? > 0);
    }
    assert_eq!(progress(h, "kills").await?, 5);
    assert_eq!(progress(h, "scott").await?, 1);
    assert_eq!(progress(h, "frank").await?, 1);
    for machine in 1..=9 {
        assert_eq!(progress(h, &format!("machine-{machine}")).await?, 1);
    }
    assert_eq!(experience(h).await?, expected_experience);
    assert_eq!((quantity(h, 3035).await?, quantity(h, 3031).await?), coins);
    let pending_xp: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM game_character_quest_xp_obligations
          WHERE character_id=encode($1,'hex')::uuid
            AND transition_key LIKE 'oteryn:quest-reward/chosen/venore-daily/%'",
    )
    .bind(id(41).as_slice())
    .fetch_one(&h.pool)
    .await?;
    assert_eq!(pending_xp, 0, "every quest XP obligation is consumed");
    let paid: Vec<String> = sqlx::query_scalar(
        "SELECT split_part(s.transition_key,'venore-daily/',2)
         FROM game_quest_reward_sources s
         JOIN game_reward_claims c ON c.character_id=s.character_id
             AND c.claimed_transaction_id=s.mint_transaction_id
         WHERE s.character_id=encode($1,'hex')::uuid
             AND s.transition_key LIKE 'oteryn:quest-reward/chosen/venore-daily/%'
             AND s.plan->>'experience'='250'
         ORDER BY 1",
    )
    .bind(id(41).as_slice())
    .fetch_all(&h.pool)
    .await?;
    assert_eq!(
        paid,
        [
            "bonus",
            "maintenance/report",
            "pathfinder/report",
            "sabotage/report"
        ]
    );
    Ok(())
}
