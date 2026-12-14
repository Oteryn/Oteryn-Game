use super::fixture::{Harness, debug, fence, id, pvp_source_death_fixture};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session, reset};
use crate::domain::CharacterId;
use crate::durability::character_death::PublicDeathCause;
use crate::durability::pvp_death_consequences::{PvpContributorKind, PvpDeathContributor};
use crate::gameplay_transport::death_ml_loss_postgres::death as death_request;

#[test]
fn unjustified_points_split_follows_rule_four_assumption() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        // Pin rule 4 independently of the production point calculation.
        for (damage_count, damage_points) in [(1, 1_000), (5, 1_000), (7, 714)] {
            reset();
            let harness =
                Harness::create_with_admission_seed(admin.clone(), "pvp_split", true, false)
                    .await?;
            prepare_current_session(&harness).await?;
            let seal = harness.recovery.seal_current().map_err(debug)?;
            let authority = harness
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let dependencies = Dependencies::new()?;
            let owner = dependencies.owner(&harness, &authority);

            let mut request = death_request(90)?;
            request.public_cause = Some(PublicDeathCause::Player {
                character_id: id(60),
            });
            let occurrence = request.occurrence;
            sqlx::query(
                "INSERT INTO game_character_pvp_state (character_id, world_id) \
                 VALUES (encode($1,'hex')::uuid, encode($2,'hex')::uuid)",
            )
            .bind(id(41).as_slice())
            .bind(id(42).as_slice())
            .execute(&harness.pool)
            .await?;
            let mut expected = Vec::new();
            let assist = 60 + damage_count;
            for seed in 60..=assist {
                let (kind, compact_kind, points) = if seed == assist {
                    (PvpContributorKind::Assist, 2, 500)
                } else {
                    (PvpContributorKind::Damage, 1, damage_points)
                };
                pvp_source_death_fixture::seed_root(&harness.pool, 41, seed, 42).await?;
                pvp_source_death_fixture::seed_ledger(
                    &harness.pool,
                    41,
                    seed,
                    true,
                    Some(compact_kind),
                    "0 seconds",
                )
                .await?;
                request.pvp_contributors.push(PvpDeathContributor {
                    character_id: CharacterId::from_bytes(id(seed)).map_err(debug)?,
                    kind,
                    unjustified: true,
                });
                expected.push((id(seed).to_vec(), points));
            }

            let mut current = fence(1)?;
            current.character_lease_generation = 2;
            owner
                .settle_source_player_death(current, request, None, None)
                .await
                .map_err(debug)?;
            let actual: Vec<(Vec<u8>, i32)> = sqlx::query_as(
                "SELECT uuid_send(character_id), points_milli \
                 FROM game_character_unjustified_points \
                 WHERE death_occurrence_id = encode($1,'hex')::uuid \
                   AND victim_character_id = encode($2,'hex')::uuid ORDER BY character_id",
            )
            .bind(occurrence.as_bytes().as_slice())
            .bind(id(41).as_slice())
            .fetch_all(&harness.pool)
            .await?;
            drop(owner);
            drop(authority);
            drop(seal);
            harness.cleanup().await?;
            assert_eq!(
                actual, expected,
                "{damage_count} damage contributors plus one assist"
            );
        }
        Ok(())
    })
}
