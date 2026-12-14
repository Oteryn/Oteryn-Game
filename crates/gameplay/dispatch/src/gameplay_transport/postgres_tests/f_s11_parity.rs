use super::cyclopedia_fixtures::support::exchange;
use super::fixture::{Harness, debug, id};
use super::kill_reward_e2e_fixtures::scenario_thread::run_async;
use super::{Dependencies, TestResult, prepare_current_session};
use crate::durability::character_build::{
    BuildCause, BuildChangeRequest, BuildOccurrence, DurableBuildState,
};
use crate::durability::fresh_admission::FreshAdmissionStore;
use crate::durability::highscore_snapshot::SnapshotCatalogues;
use crate::gameplay_transport::ComposedFreshAdmission;
use crate::gameplay_transport::capabilities::{
    BUNDLE_WORLD_OFFERED_CAPABILITIES, SelectedCapabilities,
};
use crate::gameplay_transport::connection::{AdmittedSession, FirstEntryOutcome};
use oteryn_client_ui::highscores::{self as ui, Action, HighscoresPanel};
use oteryn_protocol_oteryn::highscores::{
    self as wire, CAPABILITY_HIGHSCORES_V1, HighscoresQuery, HighscoresResult,
};
use oteryn_protocol_oteryn::highscores_loyalty::CAPABILITY_HIGHSCORES_LOYALTY_V1;
use oteryn_session::{CommandStatus, GatedCommandResult};
use std::sync::Arc;

#[test]
fn published_highscores_preserve_tied_ranks_vocation_lists_and_show_me_at_page_boundary()
-> TestResult {
    if std::env::var_os("OTERYN_TEST_POSTGRES_ADMIN_URL").is_none() {
        return Ok(());
    }
    run_async(async |admin| {
        let h = Harness::create_with_admission_seed(admin, "f_s11_parity", true, false).await?;
        prepare_current_session(&h).await?;
        let seal = h.recovery.seal_current().map_err(debug)?;
        let authority = h
            .root
            .open_character_authority(&seal)
            .await
            .map_err(debug)?;
        let deps = Dependencies::new()?;
        deps.runtime
            .lock()
            .await
            .initialize_first_entry_position(deps.actor)
            .map_err(debug)?;
        let owner = deps.owner(&h, &authority);
        deps.initialize(&owner).await;
        let mut admitted = deps.admitted;
        let session = admitted.game_session_id;
        let fence = owner
            .current_quest_fence(session)
            .await
            .map_err(debug)?
            .ok_or("session fence")?;
        let formula = crate::spell::mana_training::CompiledTrainingFormula::from_profile(
            include_bytes!(
                "../../../../../../tools/content-schema/native-gameplay/build-training.json"
            ),
            "content-1",
        )
        .map_err(debug)?;
        h.root
            .commit_character_build(
                &authority,
                &h.node,
                fence,
                BuildChangeRequest {
                    occurrence: BuildOccurrence::from_bytes(id(69)).map_err(debug)?,
                    cause: BuildCause::VocationChoice,
                    before: DurableBuildState::default(),
                    after: DurableBuildState::new("knight", (0, 0), [(10, 0); 7]).map_err(debug)?,
                    pruned_stance: None,
                },
                &formula,
            )
            .await
            .map_err(debug)?;
        let (current, _) = FreshAdmissionStore::from_root(h.root.clone())
            .current_session_at(session)
            .await?;
        admitted.item_fence = crate::gameplay_transport::item_fence_of(current);
        admitted.first_entry = FirstEntryOutcome::Positioned;
        admitted.continuity.selected_capabilities = SelectedCapabilities::select(
            BUNDLE_WORLD_OFFERED_CAPABILITIES,
            &[CAPABILITY_HIGHSCORES_V1, CAPABILITY_HIGHSCORES_LOYALTY_V1],
        )
        .ok_or("select Highscores")?;

        seed_rivals(&h.pool, current.commit().character_id().as_bytes()).await?;
        let catalogues =
            SnapshotCatalogues::activated(Arc::new(deps.achievements.clone())).map_err(debug)?;
        let published = h
            .root
            .refresh_highscore_schedule(admitted.world_id, catalogues, true)
            .await
            .map_err(debug)?;
        let experience = published
            .snapshots
            .iter()
            .find(|cut| cut.category == 1)
            .ok_or("experience cut")?;

        // Crystal 201189f8 src/game/game.cpp:9689-9749 shares ranks for ties,
        // slices by position and includes promotions under their base vocation.
        // HIGHSCORES0 sections 5-6 specify global competition ranks, name order
        // within ties and Oteryn's fixed 50-row pages.
        let mut panel = HighscoresPanel::default();
        panel.selected = true;
        panel.loyalty_selected = true;
        let first = panel_page(&owner, &mut admitted, &mut panel, 1, Action::Refresh).await?;
        assert_eq!(
            (
                first.snapshot_id,
                first.page,
                first.rows.len(),
                first.has_more
            ),
            (experience.snapshot_id, 1, 50, true)
        );
        assert_eq!(
            first
                .rows
                .iter()
                .take(48)
                .map(|row| (row.rank, row.value))
                .collect::<Vec<_>>(),
            vec![(1, 10_000); 48]
        );
        assert_eq!(
            (
                first.rows[48].name.as_str(),
                first.rows[48].rank,
                first.rows[48].value
            ),
            ("Tie Alpha", 49, 9_000)
        );
        assert_eq!(
            (
                first.rows[49].name.as_str(),
                first.rows[49].rank,
                first.rows[49].value
            ),
            ("Tie Beta", 49, 9_000)
        );
        assert_eq!(first.own_page, Some(2));
        let own = first.own_row.as_ref().ok_or("experience own row")?;
        assert_eq!((own.rank, own.level, own.value), (52, 50, 1_000));
        let second = panel_page(&owner, &mut admitted, &mut panel, 2, Action::ShowMe).await?;
        assert_eq!(
            (
                second.snapshot_id,
                second.page,
                second.rows.len(),
                second.has_more
            ),
            (first.snapshot_id, 2, 2, false)
        );
        assert_eq!(
            (
                second.rows[0].name.as_str(),
                second.rows[0].rank,
                second.rows[0].value
            ),
            ("Tie Gamma", 49, 9_000)
        );
        assert_eq!(second.rows.get(1), first.own_row.as_ref());
        let back = panel_page(&owner, &mut admitted, &mut panel, 3, Action::Previous).await?;
        assert_eq!(back, first);

        let knight = panel_page(
            &owner,
            &mut admitted,
            &mut panel,
            4,
            Action::Filter {
                category: 1,
                vocation: 1,
            },
        )
        .await?;
        assert_eq!(
            (knight.snapshot_id, knight.rows.len(), knight.own_page),
            (first.snapshot_id, 50, Some(2))
        );
        assert!(
            knight
                .rows
                .iter()
                .all(|row| matches!(row.vocation.as_str(), "knight" | "elite_knight"))
        );
        assert_eq!(
            (
                knight.rows[47].name.as_str(),
                knight.rows[47].vocation.as_str(),
                knight.rows[47].rank
            ),
            ("Tie Alpha", "elite_knight", 49)
        );
        assert_eq!(knight.rows[49], second.rows[0]);

        let druid = panel_page(
            &owner,
            &mut admitted,
            &mut panel,
            5,
            Action::Filter {
                category: 1,
                vocation: 4,
            },
        )
        .await?;
        assert_eq!(
            (
                druid.rows.len(),
                druid.rows[0].vocation.as_str(),
                druid.rows[0].rank
            ),
            (1, "druid", 1)
        );
        assert_eq!(
            (druid.own_page, druid.own_row, druid.has_more),
            (None, None, false)
        );

        // Crystal 201189f8 src/game/game.cpp:430-447,9699-9705 projects each
        // category's own value. For skills the displayed value is the level.
        for (category, expected) in (2..=9).zip([7, 21, 22, 23, 24, 25, 26, 27]) {
            let page = panel_page(
                &owner,
                &mut admitted,
                &mut panel,
                u64::from(category) + 4,
                Action::Filter {
                    category,
                    vocation: 1,
                },
            )
            .await?;
            assert_eq!(
                page.rows[0].name, "Tie Beta",
                "category {category} hidden progress"
            );
            assert_eq!((page.rows[0].value, page.rows[0].rank), (expected, 1));
            assert_eq!(
                (
                    page.rows[1].name.as_str(),
                    page.rows[1].value,
                    page.rows[1].rank
                ),
                ("Tie Alpha", expected, 2)
            );
        }

        // https://tibia.fandom.com/wiki/Bosstiary describes Boss Points as the
        // points earned for reaching tiers of each boss.
        let bosses = panel_page(
            &owner,
            &mut admitted,
            &mut panel,
            14,
            Action::Filter {
                category: 12,
                vocation: 1,
            },
        )
        .await?;
        assert_eq!(
            bosses
                .rows
                .iter()
                .take(2)
                .map(|row| (row.name.as_str(), row.rank, row.value))
                .collect::<Vec<_>>(),
            [("Tie Beta", 1, 40), ("Tie Alpha", 2, 25)]
        );

        assert!(
            bosses
                .rows
                .iter()
                .skip(2)
                .all(|row| (row.rank, row.value) == (3, 0))
        );

        // https://tibia.fandom.com/wiki/Achievements lists individual Achievement values.
        // A Friend in Need (2) and A Study in Scarlett (3) contribute to the account total.
        let achievements = panel_page(
            &owner,
            &mut admitted,
            &mut panel,
            15,
            Action::Filter {
                category: 10,
                vocation: 0,
            },
        )
        .await?;
        assert_eq!(achievements.rows.len(), 1);
        let representative = &achievements.rows[0];
        assert_eq!(
            (
                representative.name.as_str(),
                representative.rank,
                representative.value
            ),
            ("Tie Alpha", 1, 5)
        );

        // https://tibia.fandom.com/wiki/Loyalty_System describes account-owned points.
        // The negotiated legacy list projects the same account value onto its characters.
        let loyalty = panel_page(
            &owner,
            &mut admitted,
            &mut panel,
            16,
            Action::Filter {
                category: 13,
                vocation: 0,
            },
        )
        .await?;
        assert_eq!(loyalty.rows.len(), 50);
        assert!(
            loyalty
                .rows
                .iter()
                .all(|row| (row.rank, row.value) == (1, 42))
        );
        assert_eq!(loyalty.own_row.as_ref().ok_or("Loyalty own row")?.value, 42);

        drop(owner);
        drop(authority);
        drop(seal);
        h.cleanup().await?;
        println!(
            "POSTGRES_CASE_COMPLETED published_highscores_preserve_tied_ranks_vocation_lists_and_show_me_at_page_boundary"
        );
        Ok(())
    })
}

async fn panel_page(
    owner: &ComposedFreshAdmission<'_, '_, '_>,
    admitted: &mut AdmittedSession,
    panel: &mut HighscoresPanel,
    command_id: u64,
    action: Action,
) -> TestResult<HighscoresResult> {
    let command = ui::request(panel, action).ok_or("panel query")?;
    let query: HighscoresQuery = wire::decode_highscores_query(&command.payload).map_err(debug)?;
    let (status, payload) = exchange(
        owner,
        admitted,
        command_id,
        command.command_type,
        &command.payload,
    )
    .await?;
    assert_eq!(status, CommandStatus::Accepted, "{query:?}");
    ui::apply_result(
        panel,
        &GatedCommandResult {
            command_id,
            status,
            server_sequence: command_id,
            payload,
        },
    );
    let reply = panel.reply.clone().ok_or("panel result")?;
    assert_eq!((reply.category, reply.page), (query.category, query.page));
    Ok(reply)
}

async fn seed_rivals(pool: &sqlx::PgPool, character: &[u8; 16]) -> TestResult {
    let mut tx = pool.begin().await?;
    // Seed source rows only. The production job derives all ranks and filters.
    // The replicated rows represent committed test characters without opening 51 sessions.
    sqlx::query("SET LOCAL session_replication_role=replica")
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "CREATE TEMP TABLE ranking_rivals ON COMMIT DROP AS
         SELECT n,game_character_uuid_v7() AS id,game_character_uuid_v7() AS occurrence,
            CASE n WHEN 49 THEN 'Tie Alpha' WHEN 50 THEN 'Tie Beta' WHEN 51 THEN 'Tie Gamma'
                   ELSE 'Upper Rank '||chr(65+n/26)||chr(65+n%26) END AS name,
            CASE n WHEN 1 THEN 'druid' WHEN 49 THEN 'elite_knight' ELSE 'knight' END AS vocation,
            CASE WHEN n <= 48 THEN 10000 ELSE 9000 END AS xp
         FROM generate_series(1,51) n",
    )
    .execute(&mut *tx)
    .await?;
    for statement in [
        "INSERT INTO game_character_roots(character_id,account_id,world_id,lifecycle,character_revision,profile_revision,ruleset_revision,content_revision,starter_template_revision,name)
         SELECT x.id,r.account_id,r.world_id,1,r.character_revision,r.profile_revision,r.ruleset_revision,r.content_revision,r.starter_template_revision,x.name
         FROM ranking_rivals x CROSS JOIN game_character_roots r WHERE r.character_id=encode($1,'hex')::uuid",
        "INSERT INTO game_character_progression_state SELECT (jsonb_populate_record(NULL::game_character_progression_state,
            to_jsonb(p)||jsonb_build_object('character_id',x.id,'total_experience',x.xp,
                'level',CASE WHEN x.n=49 THEN 51 ELSE p.level END))).*
         FROM ranking_rivals x CROSS JOIN game_character_progression_state p WHERE p.character_id=encode($1,'hex')::uuid",
        "INSERT INTO game_character_build_state SELECT (jsonb_populate_record(NULL::game_character_build_state,
            to_jsonb(b)||jsonb_build_object('character_id',x.id,'last_build_occurrence_id',x.occurrence,'vocation',x.vocation))).*
         FROM ranking_rivals x CROSS JOIN game_character_build_state b WHERE b.character_id=encode($1,'hex')::uuid",
    ] {
        assert_eq!(sqlx::query(statement).bind(character.as_slice()).execute(&mut *tx).await?.rows_affected(), 51);
    }
    assert_eq!(sqlx::query(
        "UPDATE game_character_build_state b SET
             magic_level=7,mana_spent=n,fist_level=21,fist_tries=n,club_level=22,club_tries=n,
             sword_level=23,sword_tries=n,axe_level=24,axe_tries=n,distance_level=25,distance_tries=n,
             shielding_level=26,shielding_tries=n,fishing_level=27,fishing_tries=n
         FROM ranking_rivals x WHERE x.id=b.character_id AND n IN (49,50)",
    ).execute(&mut *tx).await?.rows_affected(), 2);
    assert_eq!(sqlx::query(
        "INSERT INTO game_character_bosstiary_progress(character_id,boss_key,kill_count,boss_points)
         SELECT id,boss,1,points FROM ranking_rivals
         JOIN (VALUES (49,'oteryn:creature.boss.a',10),(49,'oteryn:creature.boss.b',15),
                      (50,'oteryn:creature.boss.c',40)) AS p(rival,boss,points) ON n=rival",
    ).execute(&mut *tx).await?.rows_affected(), 3);
    sqlx::query(
        "INSERT INTO game_account_achievement_grant_requests(source_kind,source_event_id,achievement_key,achievement_revision,account_id,character_id,earned_at)
         SELECT 'highscore-fixture',decode(event,'hex'),achievement,'1',r.account_id,r.character_id,1
         FROM game_character_roots r CROSS JOIN (
             VALUES ('01','oteryn:achievement/a_friend_in_need'),('02','oteryn:achievement/a_study_in_scarlett')
         ) facts(event,achievement) WHERE r.character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_account_achievements(account_id,achievement_key,source_kind,source_event_id)
         SELECT account_id,achievement_key,source_kind,source_event_id
         FROM game_account_achievement_grant_requests WHERE source_kind='highscore-fixture'",
    )
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO game_account_loyalty_projections(account_id,loyalty_points,platform_revision)
         SELECT account_id,42,1 FROM game_character_roots WHERE character_id=encode($1,'hex')::uuid",
    )
    .bind(character.as_slice())
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(())
}
