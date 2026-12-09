use super::fixture::{Harness, debug, id, run};
use super::soulpit_shared_entry_fixtures::{admit, prepare_source};
use super::{Dependencies, TestResult};
use crate::domain::soulpit::EncounterEffect;
use crate::durability::soulpit::{SoulpitAction, SoulpitStepRequest};

#[test]
fn f_w07_soulpit_waves_match_crystal_boundaries_and_award_one_mastery_postgres() -> TestResult {
    if crate::bestiary_postgres_harness::configured_admin().is_none() {
        return Ok(());
    }
    super::kill_reward_e2e_fixtures::scenario_thread::run("f-w07-wave-parity", || {
        run(async |admin| {
            let h = Harness::create_with_admission_seed(admin, "f_w07_wave_parity", true, false)
                .await?;
            super::reset();
            let evidence = prepare_source(&h).await?;
            let admitted = admit(&h, &Dependencies::new()?, &evidence).await?;
            let seal = h.recovery.seal_current().map_err(debug)?;
            let authority = h
                .root
                .open_character_authority(&seal)
                .await
                .map_err(debug)?;
            let fence = admitted.destination;
            let initial = h
                .root
                .read_soulpit_encounter(
                    &authority,
                    &h.node,
                    admitted.handoff_id,
                    fence.runtime_scope,
                    fence.scope_ownership_generation,
                )
                .await
                .map_err(debug)?
                .ok_or("durable Soulpit encounter")?;
            let mut wave_start = initial.encounter.snapshot().started_at_micros;
            let mut revision = initial.revision;

            // Crystal 201189f8, data-global/lib/others/soulpit.lua:59-84,133-135.
            let waves = [
                [1, 1, 1, 1, 1, 1, 1],
                [1, 1, 1, 1, 5, 5, 5],
                [1, 1, 1, 1, 1, 15, 15],
                [1, 1, 1, 5, 5, 5, 40],
            ];
            for (wave, expected_stacks) in (1_u8..).zip(waves) {
                let spawn_at = wave_start + 4_000_000;
                let advance_at = wave_start + 4_500_000;
                let ids = [1, 2, 3, 4, 5, 6, 7].map(|slot| Some(u64::from(wave) * 100 + slot));
                let steps = [
                    (spawn_at - 1, SoulpitAction::Advance),
                    (spawn_at, SoulpitAction::Advance),
                    (
                        spawn_at,
                        SoulpitAction::Spawned {
                            wave,
                            monster_ids: ids,
                        },
                    ),
                ]
                .into_iter()
                .chain(ids.into_iter().flatten().map(|monster_id| {
                    (advance_at - 1, SoulpitAction::Defeated { wave, monster_id })
                }))
                .chain([
                    (advance_at - 1, SoulpitAction::Advance),
                    (advance_at, SoulpitAction::Advance),
                ]);
                for (index, (now_micros, action)) in steps.enumerate() {
                    let outcome = h
                        .root
                        .advance_soulpit(
                            &authority,
                            &h.node,
                            SoulpitStepRequest {
                                handoff_id: admitted.handoff_id,
                                occurrence: id(u8::try_from(150 + revision)?),
                                runtime_scope: fence.runtime_scope,
                                scope_ownership_generation: fence.scope_ownership_generation,
                                expected_revision: revision,
                                now_micros,
                                action,
                                survivors: vec![fence],
                            },
                        )
                        .await
                        .map_err(debug)?;
                    assert!(!outcome.replayed);
                    assert_eq!(outcome.revision, revision + 1);
                    match (index, outcome.effect) {
                        (
                            1,
                            EncounterEffect::SpawnWave {
                                wave: actual,
                                stacks,
                            },
                        ) => {
                            assert_eq!(actual, wave);
                            let mut stacks = stacks.map(|stack| stack.get());
                            stacks.sort_unstable();
                            assert_eq!(stacks, expected_stacks, "wave {wave}");
                        }
                        (1, effect) => {
                            return Err(format!("wave {wave} must spawn at 4s: {effect:?}").into());
                        }
                        (11, effect) if wave == 4 => assert_eq!(
                            effect,
                            EncounterEffect::Completed {
                                surviving_slots: vec![0]
                            }
                        ),
                        (11, effect) => {
                            assert_eq!(effect, EncounterEffect::WaveStarted { wave: wave + 1 })
                        }
                        (_, effect) => assert_eq!(
                            effect,
                            EncounterEffect::NoChange,
                            "wave {wave}, step {index}"
                        ),
                    }
                    revision = outcome.revision;
                }
                wave_start = advance_at;
            }
            // Crystal 201189f8, data-global/scripts/quests/soulpit/soulpit_fight.lua:100-106.
            let rewards: (i64, i64) = sqlx::query_as(
                "SELECT (SELECT count(*) FROM game_soulpit_survival_rewards WHERE handoff_id=encode($1,'hex')::uuid), \
                 (SELECT count(*) FROM game_character_animus_masteries WHERE character_id=encode($2,'hex')::uuid AND species_key=$3)",
            )
            .bind(admitted.handoff_id.as_slice())
            .bind(fence.character_id.as_bytes().as_slice())
            .bind(initial.species)
            .fetch_one(&h.pool).await?;
            assert_eq!(rewards, (1, 1));
            drop(authority);
            drop(seal);
            h.cleanup().await?;
            eprintln!(
                "POSTGRES_CASE_COMPLETED f_w07_soulpit_waves_match_crystal_boundaries_and_award_one_mastery_postgres"
            );
            Ok(())
        })
    })
}
