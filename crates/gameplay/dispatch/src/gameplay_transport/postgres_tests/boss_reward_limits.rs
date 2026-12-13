use super::TestResult;
use super::fixture::{Harness, id};
use super::kill_reward_e2e_fixtures::scenario_thread;
use oteryn_gameplay_encounters::bosses::reward_chest::{
    FrozenBossContribution, RewardParticipation, freeze_personal_rewards,
};

#[test]
fn overlord_death_with_seventeen_hit_players_drains_to_top_sixteen_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::srvenc_source_deaths_fixtures::scenario(
        "boss_rewards_overlord_support_cap",
        "earth_overlord",
    )
}

#[test]
fn kill_reward_queue_settles_next_death_after_boss_plan_refusal_postgres() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    super::srvenc_source_deaths_fixtures::scenario("boss_rewards_plan_refusal", "earth_overlord")
}

#[test]
fn boss_reward_recipient_cap_matches_postgres_trigger_for_each_census_size() -> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    scenario_thread::run_async(async |admin| {
        let h =
            Harness::create_with_admission_seed(admin, "boss_reward_limits", false, false).await?;
        scenario_thread::with_fixture(h, exercise_trigger).await
    })
}

async fn exercise_trigger(h: &Harness) -> TestResult {
    super::prepare_current_session(h).await?;
    let source = super::house_transfer_fixtures::RecoverySource::start(h).await?;
    let mut sessions = Vec::new();
    for member in 1..=50 {
        let session =
            super::boss_rewards_fixtures::privacy::admit_gameplay_peer(h, &source.evidence, member)
                .await?;
        sessions.push(Some(session.as_bytes().to_vec()));
    }
    for boss in [
        "oteryn:creature.earth_overlord",
        "oteryn:creature.energy_overlord",
        "oteryn:creature.fire_overlord",
        "oteryn:creature.ice_overlord",
        "oteryn:creature.grand_mother_foulscale",
    ] {
        let overlord = boss.ends_with("_overlord");
        for count in 0..=50u8 {
            let census = (0..count)
                .map(|index| {
                    let amount = if index == 0 { 1 } else { 2 };
                    FrozenBossContribution {
                        character: id(101 + index),
                        contribution: RewardParticipation {
                            damage_dealt: if overlord { 0 } else { amount },
                            damage_received: if overlord { amount } else { 0 },
                            healing_others: 0,
                        },
                    }
                })
                .collect::<Vec<_>>();
            let expected = if count <= 16 { 0..count } else { 1..17 };
            let awarded = census
                .iter()
                .enumerate()
                .map(|(index, _)| expected.contains(&(index as u8)))
                .collect::<Vec<_>>();
            let mut tx = h.pool.begin().await?;
            insert_census(
                &mut tx,
                boss,
                &census,
                &sessions[..usize::from(count)],
                &awarded,
            )
            .await?;
            let checked = sqlx::query("SET CONSTRAINTS game_boss_reward_deaths_complete IMMEDIATE")
                .execute(&mut *tx)
                .await;
            assert!(checked.is_ok(), "{boss} census size {count}: {checked:?}");
            tx.rollback().await?;
            let actual =
                freeze_personal_rewards::<()>(boss, id(250), 604_800_001, &census, |_, _| vec![])
                    .into_iter()
                    .map(|chest| chest.character)
                    .collect::<Vec<_>>();
            assert_eq!(
                actual,
                expected.map(|index| id(101 + index)).collect::<Vec<_>>()
            );

            if count == 17 {
                // Preserve the count and exchange equal-score characters at the boundary.
                let mut bad_census = census.clone();
                bad_census[0].contribution = bad_census[1].contribution;
                let mut tx = h.pool.begin().await?;
                insert_census(&mut tx, boss, &bad_census, &sessions[..17], &awarded).await?;
                let refusal =
                    sqlx::query("SET CONSTRAINTS game_boss_reward_deaths_complete IMMEDIATE")
                        .execute(&mut *tx)
                        .await
                        .err();
                assert_eq!(
                    refusal
                        .as_ref()
                        .and_then(sqlx::Error::as_database_error)
                        .map(|error| error.message()),
                    Some("boss reward eligibility does not match complete census"),
                );
                tx.rollback().await?;
            }
        }
    }
    // Zero-score rows earn nothing; missing or another character's session fails issuance.
    let boss = "oteryn:creature.earth_overlord";
    let zero = FrozenBossContribution {
        character: id(101),
        contribution: RewardParticipation {
            damage_dealt: 0,
            damage_received: 0,
            healing_others: 0,
        },
    };
    let mut tx = h.pool.begin().await?;
    insert_census(&mut tx, boss, &[zero], &sessions[..1], &[false]).await?;
    sqlx::query("SET CONSTRAINTS game_boss_reward_deaths_complete IMMEDIATE")
        .execute(&mut *tx)
        .await?;
    tx.rollback().await?;
    assert_eq!(
        freeze_personal_rewards::<()>(boss, id(250), 604_800_001, &[zero], |_, _| vec![]).len(),
        0,
    );
    for source_session in [None, sessions[1].clone()] {
        let mut tx = h.pool.begin().await?;
        let refusal = insert_census(&mut tx, boss, &[zero], &[source_session], &[false])
            .await
            .err();
        assert_eq!(
            refusal
                .as_ref()
                .and_then(|error| error.downcast_ref::<sqlx::Error>())
                .and_then(sqlx::Error::as_database_error)
                .map(|error| error.message()),
            Some("boss reward participant issuance mismatch"),
        );
        tx.rollback().await?;
    }
    Ok(())
}

async fn insert_census(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    boss: &str,
    census: &[FrozenBossContribution],
    sessions: &[Option<Vec<u8>>],
    awarded: &[bool],
) -> TestResult {
    // The real completeness trigger checks late deaths too. These fixtures
    // have no chest rows, so they exercise ranking without item-plan setup.
    sqlx::query(
        "INSERT INTO game_boss_reward_deaths
            (world_id, death_id, scope_kind, instance_id, scope_generation, boss_key, minted_at,
             expires_at, participant_count, eligible_count, settlement_outcome, intent)
         VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, 2, encode($2,'hex')::uuid,
                 1, $3, 1, 604800001, $4, $5, 2, $2)",
    )
    .bind(id(42).as_slice())
    .bind(id(250).as_slice())
    .bind(boss)
    .bind(i32::try_from(census.len())?)
    .bind(i32::try_from(
        awarded.iter().filter(|&&value| value).count(),
    )?)
    .execute(&mut **tx)
    .await?;
    for ((row, session), eligible) in census.iter().zip(sessions).zip(awarded) {
        sqlx::query(
            "INSERT INTO game_boss_reward_contributors
                (character_id, world_id, death_id, source_game_session_id, source_lease_generation,
                 damage_dealt, damage_received, healing_others, eligible, item_count)
             VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid, encode($3,'hex')::uuid,
                     encode($4,'hex')::uuid,
                     COALESCE((SELECT character_lease_generation FROM game_durability_reconnect_sessions
                               WHERE game_session_id=encode($4,'hex')::uuid), 1),
                     $5, $6, $7, $8, 0)",
        )
        .bind(row.character.as_slice())
        .bind(id(42).as_slice())
        .bind(id(250).as_slice())
        .bind(session.as_deref())
        .bind(i64::try_from(row.contribution.damage_dealt)?)
        .bind(i64::try_from(row.contribution.damage_received)?)
        .bind(i64::try_from(row.contribution.healing_others)?)
        .bind(eligible)
        .execute(&mut **tx)
        .await?;
    }
    Ok(())
}
