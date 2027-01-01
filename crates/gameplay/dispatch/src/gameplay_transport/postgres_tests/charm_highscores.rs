//! Category 11 projects the Charm owner's lifetime earnings after real unlocks.
use super::character_title_sources_fixtures::source_limits;
use super::maintain_ready;
use crate::bestiary_postgres_harness::{self as fixture, Harness, TestResult, WORLD, debug, id};
use crate::durability::bestiary_progress::{
    BestiaryKillOccurrence, BestiaryKillOutcome, BestiaryKillRequest,
};
use crate::durability::character_authority::ReconciledCharacterAuthority;
use crate::durability::character_progression::ProgressionInitializationRequest;
use crate::durability::charm_state::{
    BestiaryCharmEntry, BestiaryCharmFacts, CharmCommand, CharmCommandEffect,
    CharmCommandOccurrence, CharmCommandOutcome, CharmCommandRequest, CharmProgressionReadRequest,
};
use crate::durability::highscore_snapshot::SnapshotCatalogues;
use crate::durability::highscore_snapshot::reply::{HighscoresReply, answer_session_highscores};
use crate::foundation::{GameSessionId, WorldId};
use oteryn_protocol_oteryn::highscores::{HighscoresQuery, decode_highscores_result};
use std::sync::Arc;

#[test]
fn charm_highscores_rank_two_characters_after_their_unlocks() -> TestResult {
    let Some(admin) = fixture::configured_admin() else {
        return Ok(());
    };
    std::thread::Builder::new()
        .stack_size(64 << 20)
        .spawn(move || {
            let result: TestResult = fixture::runtime().and_then(|runtime| {
                runtime.block_on(async {
                    let h = Harness::create(admin, "charm_highscores", false).await?;
                    let result = scenario(&h).await;
                    h.cleanup().await?;
                    result
                })
            });
            result.map_err(|error| error.to_string())
        })?
        .join()
        .map_err(|_| "Charm highscore scenario panicked")??;
    eprintln!("charm_highscores_rank_two_characters_after_their_unlocks POSTGRES_CASE_COMPLETED");
    Ok(())
}

async fn scenario(h: &Harness) -> TestResult {
    let now = sqlx::query_scalar("SELECT floor(extract(epoch FROM clock_timestamp()))::bigint")
        .fetch_one(&h.pool)
        .await?;
    let world = WorldId::decode(&id(WORLD)).map_err(debug)?;
    for (character, account, session) in [(60, 63, 70), (61, 64, 71)] {
        crate::world_party_runtime_postgres_cases::committed_fresh_player(
            h, character, account, session, now,
        )
        .await?;
    }
    let seal = h.recovery.seal_current().map_err(debug)?;
    let authority = h
        .root
        .open_character_authority(&seal)
        .await
        .map_err(debug)?;
    let (controller, _) = crate::content::native_gameplay::test_support::activated_with_loot_tables(
        world,
        Some(include_bytes!(
            "../../../../../../tools/content-schema/native-gameplay/canary-thalom-world.json"
        )),
    );
    let active = controller.active().ok_or("active content")?;
    let native = active.native_gameplay().ok_or("native gameplay")?;
    let first = GameSessionId::decode(&id(70)).map_err(debug)?;
    let second = GameSessionId::decode(&id(71)).map_err(debug)?;
    let first_total = earn_and_unlock(h, &authority, native, first, false).await?;
    let second_total = earn_and_unlock(h, &authority, native, second, true).await?;
    assert!(second_total > first_total);

    let achievements =
        crate::achievement_catalogue::AchievementCatalogue::embedded().map_err(debug)?;
    let catalogues = SnapshotCatalogues::activated(Arc::new(achievements)).map_err(debug)?;
    let refresh = h
        .root
        .refresh_highscore_schedule(world, catalogues, false)
        .await
        .map_err(debug)?;
    let snapshot = refresh
        .snapshots
        .iter()
        .find(|snapshot| snapshot.category == 11)
        .ok_or("scheduled publication omitted Charm Points")?;
    for (session, index) in [(first, 1), (second, 0)] {
        maintain_ready(&h.root).await?;
        let reply = answer_session_highscores(
            &h.root,
            world,
            world,
            session,
            HighscoresQuery {
                category: 11,
                vocation: 0,
                page: 1,
                snapshot_id: 0,
                world: None,
                page_count: false,
                details: true,
            },
        )
        .await;
        let HighscoresReply::Result(bytes) = reply else {
            return Err(format!("Charm Points query failed: {reply:?}").into());
        };
        let result = decode_highscores_result(&bytes).map_err(debug)?;
        assert_eq!(result.category, 11);
        assert_eq!(result.snapshot_id, snapshot.snapshot_id);
        let ranks: Vec<_> = result
            .rows
            .iter()
            .map(|row| (row.rank, row.value))
            .collect();
        assert_eq!(ranks, [(1, second_total), (2, first_total)]);
        assert_eq!(result.own_page, Some(1));
        assert_eq!(result.own_row.as_ref(), result.rows.get(index));
    }
    Ok(())
}

async fn earn_and_unlock(
    h: &Harness,
    authority: &ReconciledCharacterAuthority<'_, '_>,
    native: &crate::content::native_gameplay::NativeGameplayState,
    session: GameSessionId,
    extra_reward: bool,
) -> TestResult<u64> {
    use crate::domain::charm::CharmCategory;
    use crate::domain::echo_warden::first_species_charm_points;

    let occurrence_id = |tag| {
        let mut bytes = id(tag);
        bytes[9] = session.as_bytes()[15];
        bytes
    };
    let load_fence = async || -> TestResult<_> {
        maintain_ready(&h.root).await?;
        h.root
            .read_current_gameplay_fence(authority, session)
            .await
            .map_err(debug)?
            .ok_or_else(|| "current Charm session is missing".into())
    };
    let fence = load_fence().await?;
    let context = fixture::context();
    let binding = native
        .progression()
        .ok_or("native progression")?
        .policy_for(&context.profile, &context.ruleset, &context.content)
        .map_err(debug)?;
    h.root
        .initialize_character_progression(
            authority,
            &h.node,
            fence,
            ProgressionInitializationRequest {
                context: binding.context.clone(),
                policy_revision: binding.policy_revision.clone(),
                reward_revision: binding.reward_revision.clone(),
                policy: binding.clone(),
            },
        )
        .await
        .map_err(debug)?;
    let entries = crate::content::canonical_bestiary_rows(source_limits()).map_err(debug)?;
    let (race, points) = entries
        .iter()
        .filter(|(_, points)| *points > 0)
        .min_by_key(|(race, _)| race.final_kill_threshold())
        .ok_or("rewarding Bestiary race")?;
    let mut fence = load_fence().await?;
    for kill in 0..race.final_kill_threshold() {
        let mut occurrence = occurrence_id(110);
        occurrence[10..14].copy_from_slice(&kill.to_be_bytes());
        let outcome = h
            .root
            .commit_bestiary_kill(
                authority,
                &h.node,
                fence,
                BestiaryKillRequest {
                    occurrence: BestiaryKillOccurrence::from_bytes(occurrence).map_err(debug)?,
                    race: race.clone(),
                    context: binding.context.clone(),
                    policy_revision: binding.policy_revision.clone(),
                    reward_revision: binding.reward_revision.clone(),
                },
            )
            .await
            .map_err(debug)?;
        let BestiaryKillOutcome::Committed(kill) = outcome else {
            return Err(format!("Bestiary kill did not commit: {outcome:?}").into());
        };
        fence.expected_character_revision = kill.committed_character_revision;
    }
    let facts = BestiaryCharmFacts::new(entries.iter().map(|(race, points)| BestiaryCharmEntry {
        race: race.clone(),
        charm_points: *points,
    }))
    .map_err(debug)?;
    let imported =
        crate::content::charm_source::CanonicalCharmCatalogue::embedded().map_err(debug)?;
    let catalogue = imported.catalogue();
    let charm = catalogue
        .definitions()
        .filter(|entry| entry.category == CharmCategory::Major)
        .min_by_key(|entry| entry.stage_costs[0])
        .ok_or("canonical major charm")?;
    let cost = charm.stage_costs[0];
    let stars = 5;
    let reward = first_species_charm_points(stars);
    let species_count = cost.saturating_sub(*points).div_ceil(reward) + u32::from(extra_reward);
    let mut earned = *points;
    for (index, key) in native
        .creature_profiles()
        .records
        .iter()
        .map(|record| record.profile.target.key.as_str())
        .filter(|key| {
            native
                .reward_table()
                .encounter_facts(key)
                .is_some_and(|facts| facts.bestiary_stars == Some(stars))
        })
        .take(usize::try_from(species_count)?)
        .enumerate()
    {
        let mut occurrence = occurrence_id(111);
        occurrence[10..14].copy_from_slice(&u32::try_from(index)?.to_be_bytes());
        let credit = h
            .root
            .credit_echo_warden_kill(
                authority,
                &h.node,
                fence,
                BestiaryKillOccurrence::from_bytes(occurrence).map_err(debug)?,
                key,
                stars,
            )
            .await
            .map_err(debug)?;
        assert!(credit.first_species && !credit.replayed);
        assert_eq!(credit.points, reward);
        earned += credit.points;
    }
    assert_eq!(earned, points + species_count * reward);
    let outcome = h
        .root
        .commit_charm_command(
            authority,
            &h.node,
            fence,
            CharmCommandRequest {
                occurrence: CharmCommandOccurrence::from_bytes(occurrence_id(112))
                    .map_err(debug)?,
                command: CharmCommand::UnlockNextStage {
                    charm: charm.key.clone(),
                },
                catalogue_revision: binding.context.content.clone(),
                catalogue: catalogue.clone(),
            },
            facts.clone(),
        )
        .await
        .map_err(debug)?;
    assert!(matches!(outcome, CharmCommandOutcome::Committed(committed)
        if matches!(committed.effect, CharmCommandEffect::Unlocked { cost: paid, .. } if paid == cost)));
    let view = h
        .root
        .read_character_charm_progression(
            authority,
            &h.node,
            load_fence().await?,
            CharmProgressionReadRequest {
                catalogue_revision: binding.context.content.clone(),
                catalogue: catalogue.clone(),
                races: Vec::new(),
            },
            facts,
        )
        .await
        .map_err(debug)?;
    assert_eq!(view.balance.points_spent, u64::from(cost));
    assert_eq!(view.balance.points_earned, u64::from(earned));
    Ok(view.balance.points_earned)
}
